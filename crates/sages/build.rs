fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rerun-if-env-changed=LK_CUSTOM_WEBRTC");
        println!("cargo:rerun-if-env-changed=ANDROID_NDK_HOME");
        webrtc_sys_build::configure_jni_symbols().expect("export Android WebRTC JNI symbols");
    }
}
