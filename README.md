# cutecord

A [Vencord](https://github.com/Vendicated/Vencord) fork for **Project Phoenix**, Discord's native Windows client. Written in Rust.

![cutecord's plugins inside Discord's settings](docs/settings.png)

## Install

You need [Rust](https://rustup.rs) and Discord's native client.

```
git clone https://github.com/Kaiddd/cutecord
cd cutecord
cargo build --release
target\release\cutecord.exe install
```

Quit Discord from the tray, then open it as usual. Your plugins are under **cutecord Settings** in Discord's settings.

To remove it, run `cutecord.exe uninstall`.

## Updates

In **cutecord Settings**, choose **Check for Updates** or enable **Check for Updates on Startup**. Startup checks are off by default. A check compares the build's Git commit with `Kaiddd/cutecord` on GitHub. It sends no Discord data.

Choose **View changes** to review the commits, **Not now** to dismiss, or **Update Now** to build the displayed commit. Updating needs Git and Rust on your PATH and a working Windows build toolchain. It replaces the installed copy of cutecord and leaves your checkout and settings alone. Quit Discord from the tray and reopen it to use the new build.

Only builds from Git that can fast-forward to the official main branch can update this way. For a fork with its own commits, rebuild from your checkout.

## Plugins

AnonymiseFileNames, CallTimer, ClearURLs, ColorSighted, CopyFileContents, CopyUserURLs, DisableCallIdle, DisableHardwareAcceleration, EditMessages, Experiments, FakeNitro, FavoriteEmojiFirst, FixImagesQuality, ForceOwnerCrown, iLoveSpam, KeepCurrentChannel, LoadingQuotes, MemberCount, MessageClickActions, MessageLogger, NoF1, NoOnboardingDelay, NoProfileThemes, NoReplyMention, NoTrack, NoUnblockToJump, OverrideForumDefaults, PermissionFreeWill, PhoenixAccess, PlatformIndicators, RoleColorEverywhere, ServerInfo, ShowHiddenChannels, ShowHiddenThings, ShowMeYourName, SilentTyping, SortFriendRequests, TextReplace, TypingIndicator, Unindent, UnsuppressEmbeds, UserVoiceShow, ValidReply, ValidUser, ViewIcons, ViewRaw, VoiceDownload, VoiceMessages, VolumeBooster, WhoReacted

It's early: some plugins don't look like Vencord's yet, and a Discord update can switch some off until cutecord catches up.

## Is it safe?

Client mods are against Discord's Terms of Service and can get your account banned. Accounts have been locked while using cutecord, so use it at your own risk.

WhoReacted, ValidUser, ValidReply, MemberCount and ServerInfo look up what your client doesn't know when you need it, like Vencord's. Discord's login isn't changed.

## License

[AGPL-3.0](LICENSE). Plugin ideas and names come from Vencord by [Vendicated](https://github.com/Vendicated) and contributors (GPL-3.0-or-later). ClearURLs' rules are by the [ClearURLs project](https://github.com/ClearURLs/Rules) (LGPL-3.0).
