<img src="assets/t4.svg" width="64" height="64" alt="">

# T4 Code 0.4.14

T4 is an unofficial native client for [T3 Code](https://t3.codes), written in [Blood](https://github.com/anomalyco/blood) for macOS, Linux and Android. It is released under the [MIT license](LICENSE). T4 is independent of T3 Tools, Inc.

[Download T4 and see installation instructions](https://tomaszbk.github.io/t4-code/) · [Release notes](https://github.com/tomaszbk/t4-code/releases/tag/v0.4.14)

## Connect to T3 Code

On macOS and Linux, open T4. It connects to your local T3 server or starts one for you. If T3 is missing, T4 automatically installs and starts the standalone T3 CLI. T3 Desktop is optional.

On Android, open **Devices** and scan a pairing QR code or paste a pairing link from the computer running T3. Keep that computer online while you work.

| Platform | Requirements |
| --- | --- |
| Mac | Apple silicon with macOS 14.4 or later |
| Linux | x86_64, glibc 2.38 or later and a Vulkan driver |
| Android | Android 12+ (API 31, arm64) |

## Linux without an archive

The [uncompressed Linux folder](release/linux/t4/) contains the executable, its libraries, icons and installer. Keep the directory together. To check out just this folder from the repository, use Git with sparse checkout.

```sh
git clone --depth 1 --filter=blob:none --sparse https://github.com/tomaszbk/t4-code.git
cd t4-code
git sparse-checkout set release/linux/t4
cd release/linux/t4
./install.sh
```

To run T4 without installing it, use `./t4` in that directory.

## Build and test

Use Blood 0.0.25 in a full checkout. Run these commands at the project root. The full suite includes local Git and Kai integration tests.

```sh
blood lint src
blood test --all-errors
```

Run the build script for your target platform. Outputs go to `build/` by default.

| Target | Command | Build environment |
| --- | --- | --- |
| macOS | `tools/empaquetar.sh` | A Mac with the Xcode command line tools. Produces `T4.app`. |
| Linux | `tools/linux.sh` | Linux with Clang 19+, wgpu-native v29 and the [desktop development libraries](linux/README.md). |
| Android | `tools/android.sh` | Java, Android SDK 35, Build Tools 35.0.1 and the NDK. Set `T4_ANDROID_ENV` to the path of a shell script that exports `ANDROID_HOME` and `ANDROID_NDK_HOME`. Produces a test APK. |

The packaging scripts read the release version and Android build number from [src/feed.blood](src/feed.blood). The source comments and [technical documentation](docs/paridad-t3.md) are in Spanish.

See the [third-party notices](THIRD_PARTY_NOTICES.md) for included software and licenses.
