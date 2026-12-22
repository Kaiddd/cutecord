# cutecord

A [Vencord](https://github.com/Vendicated/Vencord) fork for **Project Phoenix**, Discord's native Windows client.

Phoenix has no web page inside, so Vencord can't run in it. cutecord brings Vencord's most wanted plugins to it, written from scratch in Rust.

![cutecord's page in Discord's settings](docs/settings.png)

> [!WARNING]
> Client mods are against Discord's Terms of Service and can get an account banned. That goes for all of cutecord, and most of all for PhoenixAccess. Use it at your own risk.

## Use

1. Build it: `cargo build --release`
2. Run `target\release\cutecord.exe install`
3. Start **cutecord** from the Start menu instead of Discord

Plugins are in Discord's own settings, under **cutecord → Plugins**. `/cutecord` in any chat does the same. More options are in `%APPDATA%\cutecord\settings.toml`.

`cutecord check` shows what cutecord found in your Discord version. `cutecord uninstall` removes it.

## Plugins

| | |
|---|---|
| **Messages** | MessageLogger, NoReplyMention, ValidReply, ValidUser, MessageClickActions, TextReplace, FakeNitro, ViewRaw, CopyFileContents, WhoReacted, VoiceDownload |
| **Servers** | ShowHiddenChannels, MemberCount, ServerInfo, TypingIndicator, ForceOwnerCrown, ShowHiddenThings (timeouts) |
| **People** | ShowMeYourName, PlatformIndicators, UserVoiceShow, VolumeBooster, CopyUserURLs, ViewIcons, SortFriendRequests |
| **App** | NoTrack, Experiments, DisableCallIdle, LoadingQuotes, DisableHardwareAcceleration (new), PhoenixAccess (new) |

**Not tried in a running Discord yet:** MessageClickActions, VolumeBooster, DisableCallIdle, DisableHardwareAcceleration, VoiceDownload, ViewRaw, ViewIcons, WhoReacted, CopyFileContents, TextReplace, FakeNitro, SortFriendRequests, ShowHiddenThings, LoadingQuotes. The rest was tested in the real client, signed in to a fake server.

- **DisableHardwareAcceleration** covers watching: videos and screenshares are decoded on the CPU. H.265 has no software decoder in Discord, so it isn't available with this on.
- **PhoenixAccess** opens the client on accounts outside Discord's rollout. It does nothing if yours is in it.
- **VolumeBooster** goes up to 400%. Discord's servers are only told 200%.

**Not needed:** NoDevtoolsWarning (there is no console).

**Not there yet:** CallTimer, ColorSighted, NoF1, FavoriteEmojiFirst, FixImagesQuality, KeepCurrentChannel, NoOnboardingDelay, NoUnblockToJump, PermissionFreeWill, RoleColorEverywhere, VoiceMessages.

## How it works

cutecord starts Discord and sits between it and Discord's servers, on your PC only. Most plugins change the data on its way through, so Discord draws the result itself.

- No files of Discord's are changed and no code is injected into it. A few constants are changed in memory at start.
- Nothing is found by address. Each change is located by what it is (a name, a label, a number next to a known calculation) and checked before it's written. If an update moves something, that one plugin is skipped and the rest keeps working.
- NoTrack drops analytics and metrics, and keeps crash reports from being sent.
- Your login is never written anywhere by cutecord.

No client mod can promise that Discord won't notice it.

## Credits and license

Plugin ideas and names come from [Vencord](https://github.com/Vendicated/Vencord) by Vendicated and contributors. GPL-3.0-or-later, like Vencord.
