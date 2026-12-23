//! Gives the Windows program its icon and name.

fn main() {
    println!("cargo::rerun-if-changed=../../packaging/icons/icon.ico");
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../packaging/icons/icon.ico")
            .set("ProductName", "PDF Editor Offline")
            .set("FileDescription", "PDF Editor Offline");
        if let Err(error) = resource.compile() {
            println!("cargo::warning=The program gets no icon: {error}");
        }
    }
}
