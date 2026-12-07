#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(main);

fn main() {
    sos_app::write(b"hello from sos-app\n");
}
