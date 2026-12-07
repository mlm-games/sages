#[cfg(not(target_os = "android"))]
fn main() {
    sages::desktop_main();
}

#[cfg(target_os = "android")]
fn main() {}
