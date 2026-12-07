#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

sos_app::entry!(main);

fn main() {
    sos_app::write(b"args=[");
    sos_app::write(sos_app::arg(0).unwrap_or(b"<none>"));
    sos_app::write(b"][");
    sos_app::write(sos_app::arg(1).unwrap_or(b"<none>"));
    sos_app::write(b"] env=[");
    sos_app::write(sos_app::var(b"SDK_CONTEXT").unwrap_or(b"<none>"));
    sos_app::write(b"]\n");
}
