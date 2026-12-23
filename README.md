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

## Plugins

CallTimer, ColorSighted, CopyFileContents, CopyUserURLs, DisableCallIdle, DisableHardwareAcceleration, EditMessages, Experiments, FakeNitro, FavoriteEmojiFirst, FixImagesQuality, ForceOwnerCrown, KeepCurrentChannel, LoadingQuotes, MemberCount, MessageClickActions, MessageLogger, NoF1, NoOnboardingDelay, NoReplyMention, NoTrack, NoUnblockToJump, PermissionFreeWill, PhoenixAccess, PlatformIndicators, RoleColorEverywhere, ServerInfo, ShowHiddenChannels, ShowHiddenThings, ShowMeYourName, SortFriendRequests, TextReplace, TypingIndicator, UserVoiceShow, ValidReply, ValidUser, ViewIcons, ViewRaw, VoiceDownload, VoiceMessages, VolumeBooster, WhoReacted

It's early: some plugins don't look like Vencord's yet, and a Discord update can switch some off until cutecord catches up.

## Is it safe?

Client mods are against Discord's Terms of Service and can get your account banned. Accounts have been locked while using cutecord, so use it at your own risk.

Plugins send nothing to Discord by themselves. With **Let Plugins Ask Discord** on, WhoReacted, ValidUser, ValidReply, MemberCount and ServerInfo can look up what your client doesn't know, like Vencord's do. That's more traffic from your account.

## License

[AGPL-3.0](LICENSE). Plugin ideas and names come from Vencord by [Vendicated](https://github.com/Vendicated) and contributors (GPL-3.0-or-later).
