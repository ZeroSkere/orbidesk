#![forbid(unsafe_code)]

fn main() {
    println!("cargo:rerun-if-changed=assets/orbidesk.ico");

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/orbidesk.ico");
        res.set("ProductName", "Orbidesk");
        res.set("FileDescription", "Orbidesk Remote Desktop");
        res.set("LegalCopyright", "Orbidesk Contributors");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Failed to embed Windows icon resource: {err}");
        }
    }
}
