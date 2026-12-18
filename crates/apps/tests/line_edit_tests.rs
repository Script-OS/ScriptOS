//! apps::line_edit host 单测：按键解码、行内编辑、Tab 公共前缀。

use apps::line_edit::{
    backspace, common_prefix_len, decode, filter_commands, insert, is_command_token,
    kill_to_start, kill_word, replace_token, split_path_token, token_span, Esc, Key,
    COMMAND_COUNT,
};

#[test]
fn decode_ctrl_a_e_and_arrows() {
    let mut e = Esc::Idle;
    assert_eq!(decode(&mut e, 0x01), Some(Key::Home));
    assert_eq!(decode(&mut e, 0x05), Some(Key::End));
    assert_eq!(decode(&mut e, 0x02), Some(Key::Left));
    assert_eq!(decode(&mut e, 0x06), Some(Key::Right));
    assert_eq!(decode(&mut e, 0x09), Some(Key::Tab));
    assert_eq!(decode(&mut e, 0x10), Some(Key::Up));
    assert_eq!(decode(&mut e, 0x0e), Some(Key::Down));
    assert_eq!(decode(&mut e, 0x1b), None);
    assert_eq!(e, Esc::Esc);
    assert_eq!(decode(&mut e, b'['), None);
    assert_eq!(decode(&mut e, b'D'), Some(Key::Left));
    assert_eq!(e, Esc::Idle);
    assert_eq!(decode(&mut e, 0x1b), None);
    assert_eq!(decode(&mut e, b'['), None);
    assert_eq!(decode(&mut e, b'3'), None);
    assert_eq!(decode(&mut e, b'~'), Some(Key::Delete));
    assert_eq!(decode(&mut e, 0x1b), None);
    assert_eq!(decode(&mut e, b'['), None);
    assert_eq!(decode(&mut e, b'A'), Some(Key::Up));
    assert_eq!(decode(&mut e, 0x1b), None);
    assert_eq!(decode(&mut e, b'['), None);
    assert_eq!(decode(&mut e, b'B'), Some(Key::Down));
}

#[test]
fn hist_ring_push_up_down_and_dedup() {
    use apps::line_edit::{hist_down, hist_get, hist_push, hist_up, HIST_CAP, LINE_CAP};
    let mut store = [[0u8; LINE_CAP]; HIST_CAP];
    let mut lens = [0u16; HIST_CAP];
    let mut count = 0usize;
    let mut head = 0usize;
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"one");
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"one");
    assert_eq!(count, 1);
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"two");
    assert_eq!(count, 2);
    let mut nav = 0usize;
    assert!(hist_up(count, &mut nav));
    assert_eq!(hist_get(&store, &lens, count, head, nav), Some(&b"two"[..]));
    assert!(hist_up(count, &mut nav));
    assert_eq!(hist_get(&store, &lens, count, head, nav), Some(&b"one"[..]));
    assert!(!hist_up(count, &mut nav));
    assert!(hist_down(&mut nav));
    assert_eq!(hist_get(&store, &lens, count, head, nav), Some(&b"two"[..]));
    assert!(hist_down(&mut nav));
    assert_eq!(nav, 0);
    assert_eq!(hist_get(&store, &lens, count, head, 0), None);
}

#[test]
fn hist_dump_and_load_roundtrip() {
    use apps::line_edit::{hist_dump, hist_get, hist_load_text, hist_push, HIST_CAP, LINE_CAP};
    let mut store = [[0u8; LINE_CAP]; HIST_CAP];
    let mut lens = [0u16; HIST_CAP];
    let mut count = 0usize;
    let mut head = 0usize;
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"echo hi");
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"echo zhist");
    let mut buf = [0u8; 64];
    let n = hist_dump(&store, &lens, count, head, &mut buf);
    assert_eq!(&buf[..n], b"echo hi\necho zhist\n");
    let mut s2 = [[0u8; LINE_CAP]; HIST_CAP];
    let mut l2 = [0u16; HIST_CAP];
    let mut c2 = 9usize;
    let mut h2 = 9usize;
    hist_load_text(&mut s2, &mut l2, &mut c2, &mut h2, &buf[..n]);
    assert_eq!(c2, 2);
    assert_eq!(hist_get(&s2, &l2, c2, h2, 1), Some(&b"echo zhist"[..]));
    assert_eq!(hist_get(&s2, &l2, c2, h2, 2), Some(&b"echo hi"[..]));
}

#[test]
fn insert_middle_and_home_end_shapes() {
    let mut buf = [0u8; 32];
    let mut len = 0usize;
    let mut cur = 0usize;
    for c in b"echo" {
        assert!(insert(&mut buf, &mut len, &mut cur, *c));
    }
    assert_eq!(&buf[..len], b"echo");
    assert_eq!(cur, 4);
    cur = 2;
    assert!(insert(&mut buf, &mut len, &mut cur, b'X'));
    assert_eq!(&buf[..len], b"ecXho");
    assert!(backspace(&mut buf, &mut len, &mut cur));
    assert_eq!(&buf[..len], b"echo");
}

#[test]
fn kill_word_and_kill_to_start() {
    let mut buf = *b"ls  /tmp/x";
    let mut len = 10usize;
    let mut cur = 10usize;
    kill_word(&mut buf, &mut len, &mut cur);
    assert_eq!(&buf[..len], b"ls  ");
    assert_eq!(cur, 4);
    kill_to_start(&mut buf, &mut len, &mut cur);
    assert_eq!(len, 0);
}

#[test]
fn token_and_command_vs_path() {
    let line = b"cat /tm";
    assert_eq!(token_span(line, 7, 7), (4, 7));
    assert!(!is_command_token(line, 4));
    assert!(is_command_token(b"ca", 0));
    assert_eq!(
        split_path_token(b"/tmp/f"),
        (b"/tmp/".as_ref(), b"f".as_ref())
    );
    assert_eq!(split_path_token(b"rel"), (b"".as_ref(), b"rel".as_ref()));
}

#[test]
fn tab_common_prefix_from_command_list() {
    let mut out: [&[u8]; 8] = [&[]; 8];
    let n = filter_commands(b"c", &mut out);
    assert!(n >= 3);
    assert!(out[..n].iter().any(|c| *c == b"cat"));
    assert!(out[..n].iter().any(|c| *c == b"cd"));
    let p = common_prefix_len(&out[..n]);
    assert_eq!(p, 1);
    let n2 = filter_commands(b"cap", &mut out);
    assert_eq!(n2, 1);
    assert_eq!(out[0], b"caps");
}

#[test]
fn command_completion_covers_registered_apps_and_builtins() {
    use apps::cmd::{classify, BUILTINS};
    use sos_services::bin_protocol::BIN_APPS;

    assert_eq!(COMMAND_COUNT, BIN_APPS.len() + BUILTINS.len());
    let mut all: [&'static [u8]; COMMAND_COUNT] = [&[]; COMMAND_COUNT];
    let count = filter_commands(b"", &mut all);
    assert_eq!(count, COMMAND_COUNT);

    for (index, name) in all[..count].iter().enumerate() {
        assert!(!all[..index].contains(name), "duplicate completion: {name:?}");
    }
    for app in BIN_APPS {
        assert!(all[..count].contains(&app.name.as_bytes()));
    }
    for &(name, class) in BUILTINS {
        assert!(all[..count].contains(&name));
        assert_eq!(classify(name), class);
    }

    for missing in [
        b"head".as_slice(), b"tail", b"grep", b"test", b"lore", b"netstat",
        b"export", b"unset", b"printenv", b"call", b"alias",
    ] {
        let mut candidate: [&[u8]; 1] = [&[]; 1];
        assert_eq!(filter_commands(missing, &mut candidate), 1, "{missing:?}");
        assert_eq!(candidate[0], missing);
    }

    let mut unique: [&[u8]; COMMAND_COUNT] = [&[]; COMMAND_COUNT];
    let unique_count = filter_commands(b"nets", &mut unique);
    assert_eq!(&unique[..unique_count], &[b"netstat".as_slice()]);

    let mut full_capacity: [&'static [u8]; COMMAND_COUNT] = [&[]; COMMAND_COUNT];
    assert_eq!(filter_commands(b"", &mut full_capacity), COMMAND_COUNT);
    assert_eq!(full_capacity[COMMAND_COUNT - 1], BUILTINS.last().unwrap().0);
}

#[test]
fn replace_token_grows_and_shrinks() {
    let mut buf = [0u8; 32];
    buf[..5].copy_from_slice(b"ca /x");
    let mut len = 5usize;
    let mut cur = 2usize;
    assert!(replace_token(&mut buf, &mut len, &mut cur, 0, 2, b"cat"));
    assert_eq!(&buf[..len], b"cat /x");
    assert_eq!(cur, 3);
}

#[test]
fn ctrl_shortcuts_decode_and_edit_operations() {
    use apps::line_edit::{end, hist_clear, hist_index_prefix, hist_push, home, kill_end, HIST_CAP, LINE_CAP};

    let mut esc = Esc::Idle;
    assert_eq!(decode(&mut esc, 0x01), Some(Key::Home));        // Ctrl-A
    assert_eq!(decode(&mut esc, 0x05), Some(Key::End));         // Ctrl-E
    assert_eq!(decode(&mut esc, 0x15), Some(Key::KillToStart)); // Ctrl-U
    assert_eq!(decode(&mut esc, 0x0b), Some(Key::KillEnd));     // Ctrl-K
    assert_eq!(decode(&mut esc, 0x17), Some(Key::KillWord));    // Ctrl-W
    assert_eq!(decode(&mut esc, 0x0c), Some(Key::Clear));       // Ctrl-L
    assert_eq!(decode(&mut esc, 0x03), Some(Key::Interrupt));   // Ctrl-C

    // Ctrl-A / Ctrl-E / Ctrl-K / Ctrl-U / Ctrl-W in mid-line positions.
    let mut buf = [0u8; 32];
    buf[..15].copy_from_slice(b"echo alpha beta");
    let mut len = 15usize;
    let mut cur = 15usize;

    // Ctrl-A -> col 0, Ctrl-E -> len.
    home(&mut cur);
    assert_eq!(cur, 0);
    end(len, &mut cur);
    assert_eq!(cur, 15);

    // Ctrl-K from col 10 truncates " beta".
    cur = 10;
    kill_end(&mut len, cur);
    assert_eq!(&buf[..len], b"echo alpha");
    assert_eq!(cur, 10);

    // Ctrl-W deletes previous word "alpha".
    kill_word(&mut buf, &mut len, &mut cur);
    assert_eq!(&buf[..len], b"echo ");
    assert_eq!(cur, 5);

    // Ctrl-W skips trailing spaces and deletes "echo".
    kill_word(&mut buf, &mut len, &mut cur);
    assert_eq!(len, 0);
    assert_eq!(cur, 0);

    // Ctrl-U from middle shifts tail left and sets cursor = 0.
    buf[..11].copy_from_slice(b"prefix tail");
    len = 11;
    cur = 7;
    kill_to_start(&mut buf, &mut len, &mut cur);
    assert_eq!(&buf[..len], b"tail");
    assert_eq!(cur, 0);

    // history builtin helpers: clear + numbered prefix formatting.
    let mut store = [[0u8; LINE_CAP]; HIST_CAP];
    let mut lens = [0u16; HIST_CAP];
    let mut count = 0usize;
    let mut head = 0usize;
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"ls");
    hist_push(&mut store, &mut lens, &mut count, &mut head, b"ws list");
    assert_eq!(count, 2);
    hist_clear(&mut count, &mut head);
    assert_eq!(count, 0);
    assert_eq!(head, 0);

    let mut pfx = [0u8; 8];
    assert_eq!(hist_index_prefix(1, &mut pfx), b"  1  ");
    assert_eq!(hist_index_prefix(9, &mut pfx), b"  9  ");
    assert_eq!(hist_index_prefix(10, &mut pfx), b" 10  ");
    assert_eq!(hist_index_prefix(50, &mut pfx), b" 50  ");

    // `history` is registered for Tab command completion.
    let mut cand: [&[u8]; 2] = [&[]; 2];
    assert_eq!(filter_commands(b"hist", &mut cand), 1);
    assert_eq!(cand[0], b"history");
}

#[test]
fn ux2_subcommand_pkg_and_path_tab_completion() {
    use apps::line_edit::{
        filter_subcommands, merge_unique_candidates, parse_ls_candidates, subcommand_owner,
        subcommands_for,
    };

    // Token 0 vs Token 1 vs Token 2 detection.
    assert_eq!(subcommand_owner(b"ws", 0), None);
    assert_eq!(subcommand_owner(b"ws sw", 3), Some(&b"ws"[..]));
    assert_eq!(subcommand_owner(b"  lore tr", 7), Some(&b"lore"[..]));
    assert_eq!(subcommand_owner(b"ws switch 1", 10), None);

    // Subcommand completion for all 8 registered commands.
    let mut out: [&[u8]; 16] = [&[]; 16];
    assert_eq!(filter_subcommands(b"ws", b"sw", &mut out), 1);
    assert_eq!(out[0], b"switch");
    assert_eq!(filter_subcommands(b"ws", b"ren", &mut out), 1);
    assert_eq!(out[0], b"rename");
    assert_eq!(filter_subcommands(b"ws", b"att", &mut out), 1);
    assert_eq!(out[0], b"attention");
    assert_eq!(filter_subcommands(b"lore", b"gc", &mut out), 1);
    assert_eq!(out[0], b"gc");
    assert_eq!(filter_subcommands(b"lore", b"tr", &mut out), 1);
    assert_eq!(out[0], b"trash");
    assert_eq!(filter_subcommands(b"caps", b"tem", &mut out), 1);
    assert_eq!(out[0], b"template");
    assert_eq!(filter_subcommands(b"pkg", b"ex", &mut out), 1);
    assert_eq!(out[0], b"export");
    assert_eq!(filter_subcommands(b"ps", b"st", &mut out), 1);
    assert_eq!(out[0], b"stats");
    assert_eq!(filter_subcommands(b"top", b"--b", &mut out), 1);
    assert_eq!(out[0], b"--batch");
    assert_eq!(filter_subcommands(b"dmesg", b"--c", &mut out), 1);
    assert_eq!(out[0], b"--clear");
    assert_eq!(filter_subcommands(b"uname", b"-a", &mut out), 1);
    assert_eq!(out[0], b"-a");
    assert!(subcommands_for(b"echo").is_empty());

    // Token 0 command completion includes new UX-2 binaries + `unalias` + deduplicated `/pkg` files.
    for cmd in [
        b"df".as_slice(),
        b"which",
        b"free",
        b"uptime",
        b"uname",
        b"more",
        b"edit",
        b"kill",
        b"unalias",
        b"jobs",
        b"fg",
    ] {
        let mut hit: [&[u8]; 4] = [&[]; 4];
        let n = filter_commands(cmd, &mut hit);
        assert!(hit[..n].contains(&cmd), "missing command completion for {cmd:?}");
    }

    let pkg_ls = b"sum\ncount\ncommunity/\n@2/\n";
    let mut pbuf = [[0u8; 48]; 8];
    let mut plen = [0usize; 8];
    let mut unique_dir = false;
    // Bare Token 0 skips directory entries in /pkg (like community/ and @2/).
    let pk = parse_ls_candidates(pkg_ls, b"", false, &mut pbuf, &mut plen, &mut unique_dir);
    assert_eq!(pk, 2);
    assert!(!unique_dir);
    assert_eq!(&pbuf[0][..plen[0]], b"sum");
    assert_eq!(&pbuf[1][..plen[1]], b"count");

    let mut merged: [&[u8]; 8] = [&[]; 8];
    merged[0] = b"sleep";
    merged[1] = b"sum"; // pre-existing duplicate should not be added twice
    let total = merge_unique_candidates(
        &mut merged,
        2,
        &[&pbuf[0][..plen[0]], &pbuf[1][..plen[1]]],
    );
    assert_eq!(total, 3);
    assert_eq!(&merged[..total], &[b"sleep".as_slice(), b"sum", b"count"]);

    // Path completion includes directories and marks unique directory match with unique_dir = true.
    let pk_dir = parse_ls_candidates(pkg_ls, b"com", true, &mut pbuf, &mut plen, &mut unique_dir);
    assert_eq!(pk_dir, 1);
    assert!(unique_dir);
    assert_eq!(&pbuf[0][..plen[0]], b"community");

    // Replacing only the filename segment preserves `/pkg/` directory prefix.
    let mut line = [0u8; 32];
    line[..10].copy_from_slice(b"ls /pkg/co");
    let mut len = 10usize;
    let mut cur = 10usize;
    let (start, end) = token_span(&line, len, cur);
    let (dir_part, _name) = split_path_token(&line[start..end]);
    assert_eq!(dir_part, b"/pkg/");
    let dir_len = dir_part.len();
    assert!(replace_token(
        &mut line,
        &mut len,
        &mut cur,
        start + dir_len,
        end,
        b"community/",
    ));
    assert_eq!(&line[..len], b"ls /pkg/community/");
    assert_eq!(cur, len);

    // Verify Tab command & subcommand completion for ADR-T1 `env` and network tools.
    for cmd in [
        b"env".as_slice(),
        b"ifconfig",
        b"ping",
        b"dns",
        b"curl",
        b"netstat",
    ] {
        let mut hit: [&[u8]; 4] = [&[]; 4];
        let n = filter_commands(cmd, &mut hit);
        assert!(hit[..n].contains(&cmd), "missing command completion for {cmd:?}");
    }
    assert_eq!(filter_subcommands(b"env", b"com", &mut out), 1);
    assert_eq!(out[0], b"commit");
    assert_eq!(filter_subcommands(b"ifconfig", b"ch", &mut out), 1);
    assert_eq!(out[0], b"chan");
    assert_eq!(filter_subcommands(b"dns", b"fl", &mut out), 1);
    assert_eq!(out[0], b"flush");
    assert_eq!(filter_subcommands(b"netstat", b"-a", &mut out), 1);
    assert_eq!(out[0], b"-a");
    let mut ff_hit: [&[u8]; 4] = [&[]; 4];
    let n_ff = filter_commands(b"fast", &mut ff_hit);
    assert_eq!(&ff_hit[..n_ff], &[b"fastfetch".as_slice()]);
    assert_eq!(filter_subcommands(b"fastfetch", b"--l", &mut out), 1);
    assert_eq!(out[0], b"--logo");
}

#[test]
fn bracketed_paste_compound_csi_crlf_and_long_line_cap() {
    use apps::line_edit::{collapse_crlf, decode, insert, Esc, Key, LINE_CAP};

    assert_eq!(LINE_CAP, 512);

    // 1. Bracketed Paste `\x1b[200~...\x1b[201~` and DECSET `\x1b[?2004h/l` leave zero leaked chars.
    let mut esc = Esc::Idle;
    let mut prev_cr = false;
    let mut submitted: Vec<Vec<u8>> = Vec::new();
    let mut buf = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut cur = 0usize;

    let pasted = b"\x1b[?2004h\x1b[200~mkdir /tmp/demo\r\nwrite /tmp/demo/a.txt \"hello\"\n\x1b[201~\x1b[?2004l";
    for &b in pasted {
        if collapse_crlf(&mut prev_cr, b) {
            continue;
        }
        if let Some(key) = decode(&mut esc, b) {
            match key {
                Key::Enter => {
                    submitted.push(buf[..len].to_vec());
                    len = 0;
                    cur = 0;
                }
                Key::Char(c) => {
                    assert!(insert(&mut buf[..LINE_CAP - 1], &mut len, &mut cur, c));
                }
                Key::Ignore => {}
                other => panic!("unexpected key in paste stream: {other:?}"),
            }
        }
    }
    assert_eq!(esc, Esc::Idle);
    assert_eq!(len, 0);
    assert_eq!(
        submitted,
        vec![
            b"mkdir /tmp/demo".to_vec(),
            b"write /tmp/demo/a.txt \"hello\"".to_vec(),
        ]
    );

    // 2. Multi-parameter CSI (`\x1b[1;5C`), F5 (`\x1b[15~`), and SS3 (`\x1bOA..F`).
    let mut keys = Vec::new();
    for &b in b"\x1b[1;5C\x1b[15~\x1bOA\x1bOB\x1bOC\x1bOD\x1bOH\x1bOF\x1b[3~\x1b[4~" {
        if let Some(k) = decode(&mut esc, b) {
            keys.push(k);
        }
    }
    assert_eq!(
        keys,
        vec![
            Key::Ignore,
            Key::Ignore,
            Key::Up,
            Key::Down,
            Key::Right,
            Key::Left,
            Key::Home,
            Key::End,
            Key::Delete,
            Key::End,
        ]
    );

    // 3. Long single-line paste (> 300 bytes) fits cleanly inside LINE_CAP = 512 without clipping.
    let long_cmd = [b'x'; 360];
    for &b in &long_cmd {
        assert!(insert(&mut buf[..LINE_CAP - 1], &mut len, &mut cur, b));
    }
    assert_eq!(len, 360);
    assert_eq!(&buf[..len], &long_cmd[..]);
}
