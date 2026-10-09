//! Ordinary Native support gate over the same complete immutable self contents.
//! Success is format/profile compatibility, not publication or execution authority.
use shared::package_manifest::PackageManifest;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Contents(super::native_elf::Error),
    Declaration(shared::native_profile::Error),
    Attributes,
    Tls,
}

pub fn check_package(manifest: &PackageManifest<'_>, objects: &[&[u8]]) -> Result<(), Error> {
    super::native_elf::check_package_contents(manifest, objects).map_err(Error::Contents)?;
    for i in 0..manifest.counts()[1] {
        let executable = manifest.executable(i).unwrap();
        let raw = objects[executable.object as usize];
        let declarations =
            super::native_elf::NativeElfDeclarations::parse(raw).map_err(Error::Contents)?;
        shared::native_profile::check(&declarations.abi()).map_err(Error::Declaration)?;
        super::native_attributes::check(raw).map_err(|_| Error::Attributes)?;
        let symbols = declarations
            .check_dynamic_symbols()
            .map_err(|error| match error {
                super::native_dynamic::Error::Allocation => {
                    Error::Contents(super::native_elf::Error::Allocation)
                }
                _ => Error::Contents(super::native_elf::Error::DynamicMismatch),
            })?;
        // The loader rejects PT_TLS/relocations already. Also reject unused TLS
        // symbol declarations instead of implicitly admitting an unsupported ABI.
        if symbols
            .imports()
            .iter()
            .any(|s| s.kind == object::elf::STT_TLS)
            || symbols
                .exports()
                .iter()
                .any(|s| s.kind == object::elf::STT_TLS)
        {
            return Err(Error::Tls);
        }
    }
    Ok(())
}
