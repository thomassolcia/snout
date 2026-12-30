# Contributing

Problem reports and changes are welcome, in English or Portuguese.

## Reporting a problem

Say which system you use (the version of Windows, or the distribution, the desktop and whether it is Wayland or X11), what you typed or did, what you expected and what happened. If Snout took too long or used too much memory, the number of items in the status bar helps a lot. On Windows the service writes a log in `C:\Program Files\Snout\data\service.log`; on Linux, `journalctl -u snout` shows it. Both may have names of your files, so read them before sending.

A security problem should not go in a public issue: [report it privately](https://github.com/thomassolcia/snout/security/advisories/new).

## Changing the code

[docs/development.md](docs/development.md) explains how to run the window without installing anything and what each test covers. Before opening a pull request, run the command that checks the style, the warnings and the tests, `check.ps1` on Windows or `check.sh` on Linux:

```powershell
powershell -ExecutionPolicy Bypass -File check.ps1
```

On Windows it also checks Linux, inside WSL. If you don't have it, use `-WindowsOnly`. To have Git do this before each push, run `git config core.hooksPath .githooks` once.

Every change comes with a test. For a bug, write first the test that fails because of it, and then the fix. If something can't be tested automatically, say so in the pull request, along with how you checked it.

Memory is what decides in this project. A new dependency, a list kept ready or a library that draws the interface needs a good reason, and [docs/how-it-works.md](docs/how-it-works.md) tells the reasons behind the choices already made. The look has its own rules, in [docs/design.md](docs/design.md).

Snout is under the [GPL 3.0 or later](LICENSE), and what you send goes in under the same license.
