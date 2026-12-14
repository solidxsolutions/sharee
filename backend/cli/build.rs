fn main() {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let icon = "../../assets/sharee.ico";
        println!("cargo:rerun-if-changed={icon}");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon);
        res.set("FileDescription", "Sharee CLI");
        res.set("ProductName", "Sharee");
        res.compile().expect("embed Sharee CLI icon");
    }
}
