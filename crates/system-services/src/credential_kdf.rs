//! Fixed Credential Argon2id derivation over caller-owned SystemSecret memory.

use argon2::{Algorithm, Argon2, Block, Error, Params, Version};
use shared::credential_record::{
    ARGON2_LANES, ARGON2_MEMORY_KIB, ARGON2_PASSES, MAX_PASSWORD_BYTES, SALT_BYTES,
    VERIFIER_BYTES,
};
use zeroize::Zeroize;

/// Derive the record's fixed Argon2id v1.3 verifier using caller-owned Secret storage.
/// The caller retains the verifier; password and all workspace blocks are erased on return.
/// This function does not allocate or establish the storage's memory security class.
pub fn derive_verifier(
    password: &mut [u8],
    salt: &[u8; SALT_BYTES],
    workspace: &mut [Block],
    verifier: &mut [u8; VERIFIER_BYTES],
) -> Result<(), Error> {
    verifier.zeroize();
    let result = (|| {
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(Error::PwdTooLong);
        }
        let params = Params::new(
            ARGON2_MEMORY_KIB,
            ARGON2_PASSES,
            ARGON2_LANES,
            Some(VERIFIER_BYTES),
        )?;
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into_with_memory(password, salt, verifier, &mut *workspace)
    })();
    password.zeroize();
    workspace.iter_mut().for_each(Zeroize::zeroize);
    if result.is_err() {
        verifier.zeroize();
    }
    result
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec;

    fn erased(memory: &[Block]) -> bool {
        memory.iter().all(|block| block.as_ref().iter().all(|word| *word == 0))
    }

    #[test]
    fn fixed_record_profile_matches_openssl_and_erases_input_and_workspace() {
        // OpenSSL 3.5.9 EVP_KDF ARGON2ID: v19, m65536, t3, p4, K/X empty,
        // password=32*01, salt=16*02, output=32. threads=1 does not change lanes.
        let mut password = [1; 32];
        let mut memory = vec![Block::new(); ARGON2_MEMORY_KIB as usize];
        let mut output = [0xa5; VERIFIER_BYTES];
        derive_verifier(&mut password, &[2; SALT_BYTES], &mut memory, &mut output).unwrap();
        assert_eq!(output, [
            0xfe,0xdd,0x80,0x2b,0x86,0xb1,0x72,0x30,0x84,0x3c,0x6d,0x3f,0x02,0x5c,0x81,0xd3,
            0xf4,0x72,0xfb,0xf9,0xda,0xaf,0x26,0x89,0x7f,0xa8,0x88,0x44,0x73,0x21,0x67,0xec,
        ]);
        assert_eq!(password, [0; 32]);
        assert!(erased(&memory));
        output.zeroize();
    }

    #[test]
    fn rejected_input_and_library_error_erase_all_borrowed_secret_storage() {
        let mut password = [1; MAX_PASSWORD_BYTES + 1];
        let mut memory = [Block::new(); 1];
        memory[0].as_mut().fill(0xa5);
        let mut output = [0xa5; VERIFIER_BYTES];
        assert_eq!(derive_verifier(&mut password, &[2; SALT_BYTES], &mut memory, &mut output),
            Err(Error::PwdTooLong));
        assert!(password.iter().all(|byte| *byte == 0));
        assert!(erased(&memory));
        assert_eq!(output, [0; VERIFIER_BYTES]);

        let mut password = [1; 32];
        memory[0].as_mut().fill(0xa5);
        output.fill(0xa5);
        assert_eq!(derive_verifier(&mut password, &[2; SALT_BYTES], &mut memory, &mut output),
            Err(Error::MemoryTooLittle));
        assert_eq!(password, [0; 32]);
        assert!(erased(&memory));
        assert_eq!(output, [0; VERIFIER_BYTES]);
    }
}
