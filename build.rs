fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    println!("cargo:rerun-if-env-changed=IKM_VERSION");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        #[cfg(windows)]
        winresource::WindowsResource::new().set_icon("assets/icon.ico").compile().expect("icono");
    }
    slint_build::compile_with_config("ui/app.slint", config).expect("error en la interfaz");
}
