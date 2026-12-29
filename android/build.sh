#!/bin/sh
# Android: libeden_android.so (profile `android`: dev + opt-level 2) packed and
# signed as eden.apk. Needs the Android SDK (build-tools 36, platform 36),
# NDK 28, `cargo install cargo-ndk`, `cargo install cargo-about`,
# `rustup target add aarch64-linux-android`.
# Overrides: ANDROID_HOME, EDEN_ANDROID_NDK, EDEN_ANDROID_TARGET, EDEN_ANDROID_OUT.
# EDEN_ANDROID_KEYSTORE is the key that signs the APK, EDEN_ANDROID_KEYSTORE_PASS
# its password as apksigner takes it (file:<path>, env:<name>). Without them a
# debug key made in the output folder signs it: an update installs only over an
# APK signed with the same key.
# EDEN_ANDROID_DEBUGGABLE=1 builds a debuggable APK (adb run-as, a debugger);
# without it the APK is not debuggable.
set -e
ROOT=$(cd "$(dirname "$0")/.." && pwd)
SDK=${ANDROID_HOME:?set ANDROID_HOME to the Android SDK folder}
NDK=${EDEN_ANDROID_NDK:-$SDK/ndk/28.2.13676358}
BT=$SDK/build-tools/36.0.0
TARGET=${EDEN_ANDROID_TARGET:-$ROOT/target}
W=${EDEN_ANDROID_OUT:-$TARGET/android-apk}
cd "$ROOT"
# Eden's version, 0.<yymmdd>.<b>, and its version code, <yymmdd><b in two digits>.
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/eden-cli/Cargo.toml)
DAY=${VERSION#0.}
CODE=$((${DAY%.*} * 100 + ${DAY#*.}))
ANDROID_NDK_HOME=$NDK ANDROID_HOME=$SDK cargo ndk -t arm64-v8a -P 28 \
  build -p eden-android --lib --profile android --target-dir "$TARGET"
# Empty first: all that lies there goes into the APK.
rm -rf "$W/stage"
mkdir -p "$W/stage/lib/arm64-v8a"
# The APK's copy without debug info; the unstripped one stays in the target dir.
"$NDK"/toolchains/llvm/prebuilt/*/bin/llvm-strip* --strip-debug \
  -o "$W/stage/lib/arm64-v8a/libeden_android.so" "$TARGET/aarch64-linux-android/android/libeden_android.so"
KEYS=${EDEN_ANDROID_KEYSTORE:-$W/debug.keystore}
PASS=pass:android
if [ -n "${EDEN_ANDROID_KEYSTORE:-}" ]; then
  PASS=${EDEN_ANDROID_KEYSTORE_PASS:?set EDEN_ANDROID_KEYSTORE_PASS to the password of EDEN_ANDROID_KEYSTORE}
elif [ ! -f "$KEYS" ]; then
  echo "android/build.sh: no EDEN_ANDROID_KEYSTORE, signing with a debug key" >&2
  keytool -genkeypair -keystore "$KEYS" -storepass android -keypass android \
    -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
fi
rm -f "$W/base.apk" "$W/aligned.apk"
# The session service (android/java): javac against the platform jar, then d8 to
# classes.dex (min API 28).
JAR="$SDK/platforms/android-36/android.jar"
rm -rf "$W/classes" "$W/dex"
mkdir -p "$W/classes" "$W/dex"
javac --release 11 -Xlint:all -cp "$JAR" -d "$W/classes" $(find "$ROOT/android/java" -name '*.java')
"$BT"/d8* --lib "$JAR" --min-api 28 --output "$W/dex" $(find "$W/classes" -name '*.class')
DEBUG_MODE=
if [ "${EDEN_ANDROID_DEBUGGABLE:-0}" = 1 ]; then DEBUG_MODE=--debug-mode; fi
"$BT"/aapt2* compile --dir "$ROOT/android/res" -o "$W/res.zip"
"$BT"/aapt2* link --manifest "$ROOT/android/AndroidManifest.xml" \
  --version-code "$CODE" --version-name "$VERSION" \
  -I "$JAR" -o "$W/base.apk" $DEBUG_MODE "$W/res.zip"
# The notices the licences ask for, under assets/licenses/ in the APK: Eden's
# NOTICE and LICENSE, the crates' THIRD-PARTY-NOTICES (generated here), and the
# two interface fonts' OFL texts.
mkdir -p "$W/stage/assets/licenses"
cargo about generate --manifest-path crates/eden-android/Cargo.toml -c android/about.toml --frozen \
  -o "$W/stage/assets/licenses/THIRD-PARTY-NOTICES" android/about.hbs
cp NOTICE LICENSE crates/eden-ui/fonts/SourceSansPro-OFL.txt crates/eden-ui/fonts/FontAwesome-OFL.txt \
  "$W/stage/assets/licenses/"
cp "$W/dex/classes.dex" "$W/stage/"
# aapt2's APK holds the manifest and the name only: add the library, the dex and the notices
# (jar is the JDK's zip tool; it keeps aapt2's entries as they are).
(cd "$W/stage" && jar --update --no-manifest --file ../base.apk lib classes.dex assets)
"$BT"/zipalign* -P 16 -f 4 "$W/base.apk" "$W/aligned.apk"
if [ -f "$BT/apksigner.bat" ]; then SIGN="cmd //c $BT\\apksigner.bat"; else SIGN="$BT/apksigner"; fi
$SIGN sign --ks "$KEYS" --ks-pass "$PASS" --out "$W/eden.apk" "$W/aligned.apk"
ls -la "$W/eden.apk"
