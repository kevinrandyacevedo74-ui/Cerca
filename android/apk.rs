//! Build with rustc --edition 2021 android/apk.rs -o target/apk
use std::{env, fs, path::PathBuf, process::Command};

fn run(cmd: &mut Command) {
    let status = cmd.status().expect("Could not execute build tool");
    assert!(status.success(), "Failed: {cmd:?}");
}

fn main() {
    let sdk = PathBuf::from(env::var_os("ANDROID_HOME").expect("Set ANDROID_HOME"));
    let ndk = PathBuf::from(env::var_os("ANDROID_NDK_HOME").expect("Set ANDROID_NDK_HOME"));
    let tools = sdk.join("build-tools/35.0.0");
    let jar = sdk.join("platforms/android-35/android.jar");
    let linker =
        ndk.join("toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android29-clang");
    let key = PathBuf::from(env::var_os("CERCA_KEYSTORE").expect("Set CERCA_KEYSTORE"))
        .canonicalize()
        .unwrap();
    let work = PathBuf::from("target/apk-out");
    fs::create_dir_all(work.join("lib/arm64-v8a")).unwrap();
    run(Command::new("cargo")
        .env("ANDROID_BUILD_TOOLS_VERSION", "35.0.0")
        .env("ANDROID_PLATFORM", "35")
        .env("CC_aarch64_linux_android", &linker)
        .env("AR_aarch64_linux_android", linker.with_file_name("llvm-ar"))
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", linker)
        .env(
            "CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS",
            "-C link-arg=-Wl,-z,max-page-size=16384",
        )
        .args([
            "build",
            "--release",
            "--locked",
            "--lib",
            "--target",
            "aarch64-linux-android",
        ]));
    fs::copy(
        "target/aarch64-linux-android/release/libcerca.so",
        work.join("lib/arm64-v8a/libcerca.so"),
    )
    .unwrap();
    let aapt = tools.join("aapt2");
    run(Command::new(&aapt)
        .args(["compile", "--dir", "android/res", "-o"])
        .arg(work.join("resources.zip")));
    run(Command::new(&aapt)
        .args(["link", "--manifest", "android/AndroidManifest.xml", "-I"])
        .arg(jar)
        .arg("-o")
        .arg(work.join("base.apk"))
        .arg(work.join("resources.zip")));
    run(Command::new("zip").current_dir(&work).args([
        "-q",
        "base.apk",
        "lib/arm64-v8a/libcerca.so",
    ]));
    run(Command::new(tools.join("zipalign"))
        .current_dir(&work)
        .args(["-f", "-P", "16", "4", "base.apk", "aligned.apk"]));
    let apk = "Cerca-Android-arm64.apk";
    run(Command::new(tools.join("apksigner"))
        .current_dir(&work)
        .args(["sign", "--ks"])
        .arg(key)
        .args([
            "--ks-pass",
            "env:CERCA_KEY_PASS",
            "--out",
            apk,
            "aligned.apk",
        ]));
    run(Command::new(tools.join("apksigner"))
        .current_dir(&work)
        .args(["verify", "--verbose", apk]));
}
