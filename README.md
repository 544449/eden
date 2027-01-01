# Eden

Eden is an independent fan reimplementation of the [Guild Wars](https://www.guildwars.com) client and
[GWToolboxpp](https://github.com/gwdevhub/GWToolboxpp) in Rust and Vulkan.
It is not affiliated with, endorsed by or supported by ArenaNet or NCSOFT;
Guild Wars is their trademark.

Needs Rust ([rustup](https://rustup.rs)) and [git](https://git-scm.com). **No Vulkan SDK is needed:** the shaders are checked in already compiled.
**Building needs no game files.** `cargo build` runs on a plain checkout; the game's data is only read when Eden runs.

## Downloads

Ready-made programs are on the [releases page](https://github.com/544449/eden/releases).
Windows warns before the first start, because `eden.exe` is not signed: choose "More info", then "Run anyway".

## Building on Windows

    git clone https://github.com/544449/eden.git
    cd eden
    cargo build --release -p eden-cli
    target\release\eden.exe

## Building on Ubuntu

A desktop Ubuntu installation already has the run-time libraries (Vulkan driver, Wayland/X11, xkbcommon).
The same as on Windows, plus the C build tools and the ALSA headers:

    sudo apt install build-essential pkg-config libasound2-dev
    git clone https://github.com/544449/eden.git
    cd eden
    cargo build --release -p eden-cli
    ./target/release/eden

## Building for Android

Needs the [Android SDK](https://developer.android.com/studio) (build-tools 36, platform 36),
[NDK 28](https://developer.android.com/ndk/downloads), a JDK, and:

    rustup target add aarch64-linux-android
    cargo install cargo-ndk cargo-about
    git clone https://github.com/544449/eden.git
    cd eden
    ANDROID_HOME=<sdk folder> sh android/build.sh
    adb install target/android-apk/eden.apk

## Contributing

Pull requests are welcome. [`CONTRIBUTING.md`](CONTRIBUTING.md) says how to run the tests, which must pass, and what a pull request needs.

## Thanks

To all developers and contributors of the Guild Wars Dev Hub ([gwdevhub](https://github.com/gwdevhub)), the makers of
[GWToolbox++](https://github.com/gwdevhub/GWToolboxpp) and GWCA, and of the other projects listed in
[`NOTICE`](NOTICE): Headquarter, OpenTyria, Kryta, gMod, lz4_flex,
ambient-occlusion, XeGTAO, NVIDIA FXAA, Hash without Sine (Dave Hoskins), Noise - simplex - 2D (Inigo Quilez),
bevy-raytraced-audio, symphonia, vulkano, winit, Source Sans Pro and Font Awesome.

## Licence

`AGPL-3.0-or-later` ([`LICENSE`](LICENSE)); third-party material and its licences are listed in [`NOTICE`](NOTICE).
