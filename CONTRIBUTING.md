# Contributing

Thanks for helping! Issues and pull requests are welcome in English or Portuguese ([leia em português](CONTRIBUTING.pt-BR.md)).

## Reporting a bug

Open an [issue](https://github.com/thomassolcia/snout/issues/new/choose) with your system, the Snout version and the steps to see the problem.

Found a security problem? Please [report it privately](https://github.com/thomassolcia/snout/security/advisories/new).

## Running the project

You need stable [Rust](https://rustup.rs) and, on Windows, the Microsoft C++ build tools. On Linux, see [these steps](docs/linux.md#build).

On Windows, you can open the window over a test folder, without an administrator:

```powershell
cargo run --example folder -- C:\some\folder
cargo run
```

Use one terminal for each. If Snout is installed, stop the `snout` service first.

## Sending a change

1. Create a branch and make the change, with a test. For a bug, start with a test that fails.
2. Run the checks: `powershell -ExecutionPolicy Bypass -File check.ps1` on Windows or `sh check.sh` on Linux. The first also tests Linux through WSL; `-WindowsOnly` skips that.
3. Open a pull request saying what changed and why.

Keep in mind:

- Memory comes first. A new dependency needs a good reason.
- Text in the app and in the docs goes in both languages.
- Screens follow the [design rules](docs/design.md).

By contributing, you agree to license your work under the [GPL 3.0 or later](LICENSE).
