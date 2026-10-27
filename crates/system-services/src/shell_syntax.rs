//! Fixed-buffer parser for the M1 command syntax. It produces words and control
//! operators only; execution, redirection setup, and environment ownership belong
//! to the caller.

use shared::startup_abi::{STARTUP_ARG_MAX_BYTES, STARTUP_ARG_MAX_COUNT};

const MAX_INPUT_BYTES: usize = STARTUP_ARG_MAX_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Word,
    Pipe,
    InputRedirect,
    OutputRedirect,
    AppendRedirect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    /// Byte range in `Parsed::bytes`; operators have a zero-length range.
    pub start: usize,
    pub len: usize,
}

pub struct Parsed<'a> {
    pub bytes: &'a [u8],
    pub tokens: &'a [Token],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    InputTooLong,
    OutputTooSmall,
    TooManyTokens,
    InvalidText,
    UnterminatedQuote,
    TrailingEscape,
    InvalidVariable,
    UnsupportedSyntax,
    EmptyPipeline,
    MissingRedirectionTarget,
    MissingCommand,
}

/// Parse one command line into caller-owned byte and token buffers.
///
/// Expansion bytes are appended to the current word and are never split into
/// additional words. The lookup closure owns environment policy and storage.
pub fn parse<'env, 'out, F>(
    input: &str,
    mut lookup: F,
    output: &'out mut [u8],
    tokens: &'out mut [Token],
) -> Result<Parsed<'out>, ParseError>
where
    F: FnMut(&str) -> Option<&'env str>,
{
    let source = input.as_bytes();
    if source.len() > MAX_INPUT_BYTES {
        return Err(ParseError::InputTooLong);
    }
    if source.contains(&0) {
        return Err(ParseError::InvalidText);
    }
    let mut written = 0usize;
    let mut token_count = 0usize;
    let mut index = 0usize;
    let mut word_start = 0usize;
    let mut in_word = false;
    let mut quote = 0u8;
    let mut stage_has_command = false;
    let mut needs_target = false;
    let mut saw_any = false;

    while index < source.len() {
        let byte = source[index];
        if quote != b'\'' && byte == b'\\' {
            if index + 1 >= source.len() {
                return Err(ParseError::TrailingEscape);
            }
            begin_word(&mut in_word, &mut word_start, written);
            index += 1;
            let width = utf8_width(source[index]);
            append(&source[index..index + width], output, &mut written)?;
            index += width;
            continue;
        }

        if quote == b'\'' {
            if byte == b'\'' {
                quote = 0;
                index += 1;
            } else {
                let width = utf8_width(byte);
                append(&source[index..index + width], output, &mut written)?;
                index += width;
            }
            continue;
        }
        if quote == b'"' {
            if byte == b'"' {
                quote = 0;
                index += 1;
            } else if byte == b'$' {
                begin_word(&mut in_word, &mut word_start, written);
                index = expand(source, index, &mut lookup, output, &mut written)?;
            } else {
                let width = utf8_width(byte);
                append(&source[index..index + width], output, &mut written)?;
                index += width;
            }
            continue;
        }

        match byte {
            b' ' | b'\t' | b'\r' | b'\n' => {
                finish_word(
                    &mut in_word,
                    word_start,
                    written,
                    &mut token_count,
                    tokens,
                    &mut stage_has_command,
                    &mut needs_target,
                )?;
                index += 1;
            }
            b'\'' | b'"' => {
                begin_word(&mut in_word, &mut word_start, written);
                quote = byte;
                index += 1;
            }
            b'$' => {
                begin_word(&mut in_word, &mut word_start, written);
                index = expand(source, index, &mut lookup, output, &mut written)?;
            }
            b'|' => {
                finish_word(
                    &mut in_word,
                    word_start,
                    written,
                    &mut token_count,
                    tokens,
                    &mut stage_has_command,
                    &mut needs_target,
                )?;
                if index + 1 < source.len() && source[index + 1] == b'|' {
                    return Err(ParseError::UnsupportedSyntax);
                }
                if needs_target {
                    return Err(ParseError::MissingRedirectionTarget);
                }
                if !stage_has_command {
                    return Err(ParseError::EmptyPipeline);
                }
                push_token(TokenKind::Pipe, written, written, tokens, &mut token_count)?;
                stage_has_command = false;
                saw_any = true;
                index += 1;
            }
            b'<' | b'>' => {
                finish_word(
                    &mut in_word,
                    word_start,
                    written,
                    &mut token_count,
                    tokens,
                    &mut stage_has_command,
                    &mut needs_target,
                )?;
                if needs_target {
                    return Err(ParseError::MissingRedirectionTarget);
                }
                let kind = if byte == b'<' {
                    if index + 1 < source.len() && source[index + 1] == b'<' {
                        return Err(ParseError::UnsupportedSyntax);
                    }
                    TokenKind::InputRedirect
                } else if index + 1 < source.len() && source[index + 1] == b'>' {
                    index += 1;
                    TokenKind::AppendRedirect
                } else {
                    TokenKind::OutputRedirect
                };
                if index + 1 < source.len() && matches!(source[index + 1], b'<' | b'>') {
                    return Err(ParseError::UnsupportedSyntax);
                }
                push_token(kind, written, written, tokens, &mut token_count)?;
                needs_target = true;
                saw_any = true;
                index += 1;
            }
            b'*' | b'?' | b'[' | b']' | b';' | b'&' | b'`' | b'(' | b')' => {
                return Err(ParseError::UnsupportedSyntax)
            }
            _ => {
                begin_word(&mut in_word, &mut word_start, written);
                let width = utf8_width(byte);
                append(&source[index..index + width], output, &mut written)?;
                index += width;
            }
        }
    }

    if quote != 0 {
        return Err(ParseError::UnterminatedQuote);
    }
    finish_word(
        &mut in_word,
        word_start,
        written,
        &mut token_count,
        tokens,
        &mut stage_has_command,
        &mut needs_target,
    )?;
    if needs_target {
        return Err(ParseError::MissingRedirectionTarget);
    }
    if saw_any && !stage_has_command {
        return Err(ParseError::EmptyPipeline);
    }
    if token_count == 0 {
        return Err(ParseError::MissingCommand);
    }
    Ok(Parsed {
        bytes: &output[..written],
        tokens: &tokens[..token_count],
    })
}

fn begin_word(in_word: &mut bool, start: &mut usize, written: usize) {
    if !*in_word {
        *in_word = true;
        *start = written;
    }
}

fn finish_word(
    in_word: &mut bool,
    start: usize,
    written: usize,
    count: &mut usize,
    tokens: &mut [Token],
    stage_has_command: &mut bool,
    needs_target: &mut bool,
) -> Result<(), ParseError> {
    if !*in_word {
        return Ok(());
    }
    push_token(TokenKind::Word, start, written, tokens, count)?;
    *in_word = false;
    if *needs_target {
        *needs_target = false;
    } else {
        *stage_has_command = true;
    }
    Ok(())
}

fn push_token(
    kind: TokenKind,
    start: usize,
    end: usize,
    tokens: &mut [Token],
    count: &mut usize,
) -> Result<(), ParseError> {
    if *count >= STARTUP_ARG_MAX_COUNT || *count >= tokens.len() {
        return Err(ParseError::TooManyTokens);
    }
    tokens[*count] = Token {
        kind,
        start,
        len: end - start,
    };
    *count += 1;
    Ok(())
}

fn append(bytes: &[u8], output: &mut [u8], written: &mut usize) -> Result<(), ParseError> {
    let end = written
        .checked_add(bytes.len())
        .filter(|end| *end <= output.len() && *end <= STARTUP_ARG_MAX_BYTES)
        .ok_or(ParseError::OutputTooSmall)?;
    output[*written..end].copy_from_slice(bytes);
    *written = end;
    Ok(())
}

fn expand<'env, F>(
    source: &[u8],
    dollar: usize,
    lookup: &mut F,
    output: &mut [u8],
    written: &mut usize,
) -> Result<usize, ParseError>
where
    F: FnMut(&str) -> Option<&'env str>,
{
    let start = dollar + 1;
    if start >= source.len() || source[start] == b'(' || source[start] == b'{' {
        return Err(ParseError::UnsupportedSyntax);
    }
    let mut end = start + 1;
    if source[start] != b'?' {
        if !is_name_start(source[start]) {
            return Err(ParseError::InvalidVariable);
        }
        while end < source.len() && is_name_continue(source[end]) {
            end += 1;
        }
    }
    let name = core::str::from_utf8(&source[start..end]).map_err(|_| ParseError::InvalidText)?;
    if let Some(value) = lookup(name) {
        if value.as_bytes().contains(&0) {
            return Err(ParseError::InvalidText);
        }
        append(value.as_bytes(), output, written)?;
    }
    Ok(end)
}

const fn is_name_start(byte: u8) -> bool {
    byte == b'_' || (byte >= b'A' && byte <= b'Z') || (byte >= b'a' && byte <= b'z')
}

const fn is_name_continue(byte: u8) -> bool {
    is_name_start(byte) || (byte >= b'0' && byte <= b'9')
}

const fn utf8_width(byte: u8) -> usize {
    if byte < 0x80 {
        1
    } else if byte < 0xE0 {
        2
    } else if byte < 0xF0 {
        3
    } else {
        4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_empty_words_and_expansion_preserve_word_boundaries() {
        let mut bytes = [0; 4096];
        let mut tokens = [Token { kind: TokenKind::Word, start: 0, len: 0 }; 256];
        let parsed = parse(
            "run '' \"$ARG\" '$ARG'",
            |name| (name == "ARG").then_some("two words"),
            &mut bytes,
            &mut tokens,
        )
        .unwrap();
        let words: [&[u8]; 4] = [
            &parsed.bytes[parsed.tokens[0].start..parsed.tokens[0].start + parsed.tokens[0].len],
            &parsed.bytes[parsed.tokens[1].start..parsed.tokens[1].start + parsed.tokens[1].len],
            &parsed.bytes[parsed.tokens[2].start..parsed.tokens[2].start + parsed.tokens[2].len],
            &parsed.bytes[parsed.tokens[3].start..parsed.tokens[3].start + parsed.tokens[3].len],
        ];
        assert_eq!(words, [b"run".as_slice(), b"".as_slice(), b"two words".as_slice(), b"$ARG".as_slice()]);
    }

    #[test]
    fn status_expands_unquoted_and_double_quoted_but_not_single_quoted() {
        let mut bytes = [0; 4096];
        let mut tokens = [Token { kind: TokenKind::Word, start: 0, len: 0 }; 256];
        let parsed = parse(
            "echo $?FOO '$?' \"$?\"",
            |name| (name == "?").then_some("7"),
            &mut bytes,
            &mut tokens,
        )
        .unwrap();
        let words: [&[u8]; 4] = [
            &parsed.bytes[parsed.tokens[0].start..parsed.tokens[0].start + parsed.tokens[0].len],
            &parsed.bytes[parsed.tokens[1].start..parsed.tokens[1].start + parsed.tokens[1].len],
            &parsed.bytes[parsed.tokens[2].start..parsed.tokens[2].start + parsed.tokens[2].len],
            &parsed.bytes[parsed.tokens[3].start..parsed.tokens[3].start + parsed.tokens[3].len],
        ];
        assert_eq!(words, [b"echo".as_slice(), b"7FOO".as_slice(), b"$?".as_slice(), b"7".as_slice()]);
    }

    #[test]
    fn redirections_and_pipeline_remain_ordered_tokens() {
        let mut bytes = [0; 4096];
        let mut tokens = [Token { kind: TokenKind::Word, start: 0, len: 0 }; 256];
        let parsed = parse("cat < in | grep x >> out", |_| None, &mut bytes, &mut tokens).unwrap();
        let kinds: [&TokenKind; 8] = [
            &parsed.tokens[0].kind,
            &parsed.tokens[1].kind,
            &parsed.tokens[2].kind,
            &parsed.tokens[3].kind,
            &parsed.tokens[4].kind,
            &parsed.tokens[5].kind,
            &parsed.tokens[6].kind,
            &parsed.tokens[7].kind,
        ];
        assert_eq!(kinds, [
            &TokenKind::Word,
            &TokenKind::InputRedirect,
            &TokenKind::Word,
            &TokenKind::Pipe,
            &TokenKind::Word,
            &TokenKind::Word,
            &TokenKind::AppendRedirect,
            &TokenKind::Word,
        ]);
    }

    #[test]
    fn rejects_empty_pipeline_and_unsupported_expansion() {
        let mut bytes = [0; 4096];
        let mut tokens = [Token { kind: TokenKind::Word, start: 0, len: 0 }; 256];
        assert_eq!(parse("a || b", |_| None, &mut bytes, &mut tokens).err(), Some(ParseError::UnsupportedSyntax));
        assert_eq!(parse("a |", |_| None, &mut bytes, &mut tokens).err(), Some(ParseError::EmptyPipeline));
        assert_eq!(parse("a $(b)", |_| None, &mut bytes, &mut tokens).err(), Some(ParseError::UnsupportedSyntax));
    }
}
