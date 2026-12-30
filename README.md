# cutecord

A [Vencord](https://github.com/Vendicated/Vencord) fork for **Project Phoenix**, Discord's native Windows client. Written in Rust.

![cutecord's plugins inside Discord's settings](docs/settings.png)

## Install

You need Discord's native client. Download [cutecord.exe](https://github.com/Kaiddd/cutecord/releases/latest/download/cutecord.exe), then open a terminal in that folder and run:

```
.\cutecord.exe install
```

Quit Discord from the tray, then open it as usual. If Discord starts with Windows, cutecord does too. Your plugins are under **cutecord Settings** in Discord's settings. As in Vencord they're off until you turn them on, except for NoTrack and PhoenixAccess, which opens the native client.

To remove it, run `cutecord.exe uninstall`.

When Discord starts, cutecord looks for a new release of this repository. If there's one, it shows what changed and an **Update Now** button. To have updates installed without being asked, turn on **Automatically update** in cutecord Settings.

### Build it yourself

With [Rust](https://rustup.rs):

```
git clone https://github.com/Kaiddd/cutecord
cd cutecord
cargo build --release
target\release\cutecord.exe install
```

## Plugins

AnonymiseFileNames, CallTimer, ClearURLs, ColorSighted, CopyFileContents, CopyUserURLs, DisableCallIdle, DisableHardwareAcceleration, EditMessages, Experiments, FakeNitro, FavoriteEmojiFirst, FixImagesQuality, ForceOwnerCrown, iLoveSpam, KeepCurrentChannel, LoadingQuotes, MemberCount, MessageClickActions, MessageLogger, NoF1, NoOnboardingDelay, NoProfileThemes, NoReplyMention, NoTrack, NoUnblockToJump, OverrideForumDefaults, PermissionFreeWill, PhoenixAccess, PlatformIndicators, RoleColorEverywhere, ServerInfo, ShowHiddenChannels, ShowHiddenThings, ShowMeYourName, SilentTyping, SortFriendRequests, SpotifyCrack, TextReplace, Translate, TypingIndicator, Unindent, UnsuppressEmbeds, UserVoiceShow, ValidReply, ValidUser, ViewIcons, ViewRaw, VoiceDownload, VoiceMessages, VolumeBooster, WhoReacted

It's early: some plugins don't look like Vencord's yet, and a Discord update can switch some off until cutecord catches up.

Translate sends the full text of a message to the selected provider only when you choose Translate on that message. It uses Google Translate by default. To change the language or provider, open the plugin's settings. Choose Dismiss to remove a translation. Outgoing messages are unchanged.

## Is it safe?

Client mods are against Discord's Terms of Service and can get your account banned. Accounts have been locked while using cutecord, so use it at your own risk.

WhoReacted, ValidUser, ValidReply, MemberCount and ServerInfo look up what your client doesn't know when you need it, like Vencord's. Discord's login isn't changed.

## License

[AGPL-3.0](LICENSE). Plugin ideas and names come from Vencord by [Vendicated](https://github.com/Vendicated) and contributors (GPL-3.0-or-later). ClearURLs' rules are by the [ClearURLs project](https://github.com/ClearURLs/Rules) (LGPL-3.0).
