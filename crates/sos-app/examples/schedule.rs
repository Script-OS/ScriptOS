#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(main);

fn main() {
    let before = sos_app::monotonic_ticks();
    sos_app::yield_now();
    let after = sos_app::monotonic_ticks();

    sos_app::write(sos_app::arg(0).unwrap_or(b"schedule"));
    if after >= before {
        sos_app::write(b" resumed with monotonic ticks\n");
    } else {
        sos_app::write(b" clock moved backwards\n");
    }
}
