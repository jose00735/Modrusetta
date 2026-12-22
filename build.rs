fn main() {
    println!("cargo:rerun-if-changed=assets/modrusetta.ico");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/modrusetta.ico");
        res.set("ProductName", "Modrusetta");
        res.set("FileDescription", "Modrusetta: Fabric mods for Horizon");
        if let Err(e) = res.compile() {
            println!("cargo:warning=no icon in the program: {e}");
        }
    }
}
