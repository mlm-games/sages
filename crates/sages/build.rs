fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android")
        && std::env::var_os("CARGO_FEATURE_CALLS").is_some()
    {
        println!("cargo:rerun-if-env-changed=LK_CUSTOM_WEBRTC");
        println!("cargo:rerun-if-env-changed=ANDROID_NDK_HOME");
        webrtc_sys_build::configure_jni_symbols().expect("export Android WebRTC JNI symbols");
        let jar = webrtc_sys_build::webrtc_dir().join("libwebrtc.jar");
        println!("cargo:rerun-if-changed={}", jar.display());
        println!("cargo:rerun-if-changed=android/libwebrtc.jar");
        assert!(
            std::fs::read("android/libwebrtc.jar").expect("packaged WebRTC JAR")
                == std::fs::read(&jar).expect("WebRTC SDK JAR"),
            "Update android/libwebrtc.jar and its license from {}",
            jar.display()
        );
    }
}
