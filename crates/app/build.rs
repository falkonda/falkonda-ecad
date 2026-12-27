//! Gives the program for Windows its icon and what the system shows about it.

fn main() {
    println!("cargo::rerun-if-changed=windows/falkonda.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    let mut about = winresource::WindowsResource::new();
    about
        .set_icon_with_id("windows/falkonda.ico", "1")
        .set("ProductName", "Falkonda")
        .set("FileDescription", "Falkonda")
        .set("LegalCopyright", "GNU GPL, version 3 or later");
    about.compile().expect("the icon goes into the program");
}
