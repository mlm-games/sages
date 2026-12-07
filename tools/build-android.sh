#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
if [[ -z ${LK_CUSTOM_WEBRTC:-} ]]; then
    cache="${XDG_CACHE_HOME:-$HOME/.cache}/sages/webrtc-a545de4"
    mkdir -p "$cache"
    cache="$(realpath "$cache")"
    exec 9>"$cache/.lock"
    flock 9
    LK_CUSTOM_WEBRTC="$cache/android-arm64-release"
    if [[ ! -f "$LK_CUSTOM_WEBRTC/libwebrtc.jar" || ! -f "$LK_CUSTOM_WEBRTC/lib/libwebrtc.a" ]]; then
        archive="$cache/webrtc-android-arm64-release.zip"
        curl --fail --location --retry 3 --output "$archive" \
            "https://github.com/livekit/rust-sdks/releases/download/webrtc-a545de4/webrtc-android-arm64-release.zip"
        printf '%s  %s\n' 1e481a9bf70bf885464844e9ff53a5e62ca84619fe5ddf48531ddf3f5b5b68f3 "$archive" | sha256sum --check
        unzip -oq "$archive" -d "$cache"
    fi
fi

export LK_CUSTOM_WEBRTC="$(realpath "$LK_CUSTOM_WEBRTC")"
cp "$LK_CUSTOM_WEBRTC/libwebrtc.jar" crates/sages/android/libwebrtc.jar
"${CARGO_RAPK:-cargo-rapk}" rapk build -p sages --target aarch64-linux-android --lib "$@"

# cargo-rapk does not emit android:enableOnBackInvokedCallback, without which
# Android never delivers predictive-back progress events. Patch the generated
# manifest, then realign and resign with the same debug key rapk used.
apk="target/debug/apk/sages.apk"
text_manifest="target/debug/apk/AndroidManifest.xml"
if [[ -f $apk && -f $text_manifest ]] && ! grep -q enableOnBackInvokedCallback "$text_manifest"; then
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT
    sed 's/<application /<application android:enableOnBackInvokedCallback="true" /' \
        "$text_manifest" > "$tmp/AndroidManifest.xml"
    sdk_root="${ANDROID_HOME:-$HOME/Android/Sdk}"
    android_jar="$(ls -d "$sdk_root"/platforms/android-*/android.jar | sort -V | tail -1)"
    aapt2 link -I "$android_jar" --manifest "$tmp/AndroidManifest.xml" \
        -o "$tmp/manifest.apk" --min-sdk-version 26 --target-sdk-version 35
    python3 - "$apk" "$tmp/manifest.apk" "$tmp/unsigned.apk" <<'PY'
import sys, zipfile
src, manifest_apk, dst = sys.argv[1:4]
with zipfile.ZipFile(manifest_apk) as z:
    manifest = z.read("AndroidManifest.xml")
with zipfile.ZipFile(src) as zin, zipfile.ZipFile(dst, "w") as zout:
    zout.writestr("AndroidManifest.xml", manifest)
    for item in zin.infolist():
        if item.filename == "AndroidManifest.xml" or item.filename.startswith("META-INF/"):
            continue
        zout.writestr(item, zin.read(item.filename))
PY
    zipalign -f -p 4 "$tmp/unsigned.apk" "$tmp/aligned.apk"
    apksigner sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
        --key-pass pass:android --ks-key-alias androiddebugkey --out "$tmp/signed.apk" "$tmp/aligned.apk"
    mv "$tmp/signed.apk" "$apk"
fi
