<img src="assets/icon.svg" width="64" height="64" alt="">

# T4 Code

A native client for [T3 Code](https://t3.codes), for Mac and Android, written in Rust. It connects to the T3 Code that already runs on your computer and shows the same threads.

**Unofficial.** T4 Code is an independent project. It is not affiliated with, endorsed by or maintained by T3 Tools, Inc.

**[Download it here](https://tomaszbk.github.io/t4-code/)**, with instructions for each device, or see [every version](https://github.com/tomaszbk/t4-code/releases).

## Build

```sh
cargo run --release -p t4     # Mac
cargo test
tools/android.sh <folder>     # Android; needs the SDK and the NDK
```

The interface uses [Rune](https://github.com/anomalyco/rune) and parts of [OpenCode](https://github.com/anomalyco/opencode). Our modified copies are in the `rune` and `opencode` branches of this repository, and Cargo downloads them by itself. The patches are in `tools/rune` and `tools/opencode`.

The website is in `docs`. The comments in the code are in Spanish.

## License

[MIT](LICENSE). T4 includes code from T3 Code, OpenCode, Rune and other open source projects: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
