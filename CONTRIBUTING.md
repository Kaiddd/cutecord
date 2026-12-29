# Contributing

Pull requests are welcome. Please keep each one to one plugin or one fix.

## AI models

**Say which AI models you used in every pull request**, with the exact name and version, and what you used them for. If you didn't use any, say that. Pull requests that leave this out won't be merged until it's added.

**Only top frontier models are allowed**: the strongest current model of a leading AI lab. Contributions made with smaller, older or cheaper models aren't accepted, including "mini", "flash" and "lite" versions and small local models. cutecord changes a running program's memory, so code that only looks right can crash Discord or get somebody's account locked. If you're not sure whether a model counts, ask in an issue first.

Code you wrote yourself, without AI, is just as welcome.

You're responsible for what you submit, whoever or whatever wrote it. Read it, understand it and be ready to explain it.

Put this in your pull request:

```
AI models used: <name and version, or "none">
Used for: <code, research, tests, ...>
Tested: <which tests, and whether you've seen it work in Discord>
```

## Code

- Plugins should look and work like [Vencord's](https://github.com/Vendicated/Vencord), with the same names, options and defaults. New ones start turned off.
- Find things in Discord by pattern, never by a fixed address. If something isn't found, only that feature may stop working.
- Before you open a pull request, run these with Rust 1.98.1. GitHub checks them too:
  ```
  cargo fmt
  rustfmt --edition 2021 inside/lib.rs
  cargo clippy --all-targets -- -D warnings
  ```
  Don't reformat with other settings. If a warning is wrong, allow it at that one place and say why.
- Add tests, and run `cargo test --release` with `CUTECORD_TEST_EXE` set to a copy of Discord's native `Discord.exe`. Without it, the tests against the real client check nothing, and GitHub can't run those, so say in the pull request that you did.
- Don't send Discord requests that Vencord's plugin wouldn't make.
- Don't hide cutecord from Discord's checks for modified clients.
- Never include tokens, private messages, real people's IDs, logs, crash dumps or Discord's own files.

## Releases

Pushing to `main` updates nobody. To send an update to everyone, raise `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, and push both. GitHub then tests, builds and publishes a release with that version, and everybody's cutecord offers it the next time Discord starts, with the names of the commits since their version. Published releases are never changed: fix a bad one with a higher version. Leave the version alone in pull requests.

Contributions are licensed under [AGPL-3.0](LICENSE), like the rest of cutecord.
