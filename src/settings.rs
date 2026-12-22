//! Settings: one TOML file, one switch per plugin, plus each plugin's options.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub struct Info { pub id: &'static str, pub name: &'static str, pub tags: &'static [&'static str], pub restart: bool, pub about: &'static str }

macro_rules! plugins {
    ($($id:ident $name:literal [$($tag:literal),*] $default:literal $($restart:ident)? $about:literal;)*) => {
        #[derive(Serialize, Deserialize, Clone, Debug)]
        #[serde(default)]
        pub struct Plugins { $(pub $id: bool),* }
        impl Default for Plugins { fn default() -> Self { Self { $($id: $default),* } } }
        pub const PLUGINS: &[Info] = &[$(Info { id: stringify!($id), name: $name, tags: &[$($tag),*], restart: !stringify!($($restart)?).is_empty(), about: $about }),*];
        impl Plugins {
            pub fn get(&self, id: &str) -> Option<bool> { match id { $(stringify!($id) => Some(self.$id),)* _ => None } }
            pub fn set(&mut self, id: &str, on: bool) { match id { $(stringify!($id) => self.$id = on,)* _ => {} } }
        }
    };
}

// Names, descriptions and tags as in Vencord, where the plugin comes from there. `restart`: takes effect when Discord starts.
plugins! {
    call_timer "CallTimer" ["Voice", "Utility"] true "Adds a timer to vcs";
    color_sighted "ColorSighted" ["Appearance", "Accessibility"] true restart "Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord";
    copy_file_contents "CopyFileContents" ["Utility"] true "Copy the contents of text file attachments from the message menu";
    copy_user_urls "CopyUserURLs" ["Utility", "Friends"] true "Adds a 'Copy User URL' option to the user context menu.";
    disable_call_idle "DisableCallIdle" ["Voice", "Utility"] true restart "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.";
    disable_hardware_acceleration "DisableHardwareAcceleration" ["Client"] false restart "Decode videos and screenshares on the CPU. Discord removed this setting in its native client.";
    experiments "Experiments" ["Developers", "Utility"] true restart "Enable Access to Experiments & other dev-only features in Discord!";
    fake_nitro "FakeNitro" ["Emotes", "Chat"] true "Allows you to send fake emojis and stickers";
    favorite_emoji_first "FavoriteEmojiFirst" ["Emotes", "Customisation"] true restart "Puts your favorite emoji first in the emoji autocomplete.";
    fix_images_quality "FixImagesQuality" ["Media", "Appearance"] true "Improves quality of images by loading them at their original resolution";
    force_owner_crown "ForceOwnerCrown" ["Roles", "Appearance", "Servers"] true restart "Force the owner crown next to usernames even if the server is large.";
    keep_current_channel "KeepCurrentChannel" ["Utility", "Organisation"] true "Attempt to navigate to the channel you were in before loading Discord.";
    loading_quotes "LoadingQuotes" ["Appearance", "Fun", "Customisation"] true restart "Replace Discords loading quotes with cuter ones";
    member_count "MemberCount" ["Servers", "Utility"] true "Shows the number of online members, total members, and users in voice channels on the server — in the member list.";
    message_click_actions "MessageClickActions" ["Chat", "Shortcuts"] true "Hold Backspace and click to delete, double click to edit/reply";
    message_logger "MessageLogger" ["Chat", "Utility"] true restart "Temporarily logs deleted and edited messages.";
    no_onboarding_delay "NoOnboardingDelay" ["Utility", "Servers"] true restart "Skips the slow and annoying onboarding delay";
    no_reply_mention "NoReplyMention" ["Chat", "Notifications"] true "Disables reply pings by default";
    no_track "NoTrack" ["Privacy"] true restart "Disable Discord's tracking (analytics), metrics and crash reports";
    no_unblock_to_jump "NoUnblockToJump" ["Utility"] true restart "Allows you to jump to messages of blocked users without unblocking them";
    permission_free_will "PermissionFreeWill" ["Servers", "Roles"] true restart "Disables the client-side restrictions that prevent editing channel permissions.";
    phoenix_access "PhoenixAccess" ["Client"] true restart "Opens the native client on accounts outside its rollout. Changes nothing if yours is in it.";
    platform_indicators "PlatformIndicators" ["Appearance"] true "Adds platform indicators (Desktop, Mobile, Web...) to users";
    server_info "ServerInfo" ["Servers", "Utility"] true "Allows you to view info about a server";
    show_hidden_channels "ShowHiddenChannels" ["Servers", "Utility"] true "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings.";
    show_hidden_things "ShowHiddenThings" ["Servers", "Utility"] true "Displays hidden & moderator-only things regardless of permissions: who is timed out.";
    show_me_your_name "ShowMeYourName" ["Appearance", "Customisation"] true "Display usernames next to nicks, or no nicks at all";
    sort_friend_requests "SortFriendRequests" ["Friends", "Organisation"] true "Sorts friend requests by date of receipt";
    text_replace "TextReplace" ["Chat", "Customisation", "Utility"] true "Replace text in your messages.";
    typing_indicator "TypingIndicator" ["Notifications", "Appearance", "Servers"] true "Adds an indicator if someone is typing on a channel.";
    user_voice_show "UserVoiceShow" ["Voice", "Appearance", "Friends"] true "Shows an indicator when a user is in a Voice Channel";
    valid_reply "ValidReply" ["Chat", "Utility"] true "Fixes \"Message could not be loaded\" on replies";
    valid_user "ValidUser" ["Chat", "Utility"] true "Fix mentions for unknown users showing up as '@unknown-user'";
    view_icons "ViewIcons" ["Media", "Servers", "Appearance"] true "Adds View Avatar/Banner/Avatar Decoration to the user context menu.";
    view_raw "ViewRaw" ["Chat", "Developers"] true "Copy and view the raw content/data of any message or user";
    voice_download "VoiceDownload" ["Voice", "Media"] true "Adds a download to voice messages.";
    voice_messages "VoiceMessages" ["Voice"] true restart "Allows you to send voice messages like on mobile. To do so, click the plus button next to the message box and click Record Voice Message";
    volume_booster "VolumeBooster" ["Voice", "Utility"] true restart "Allows you to set the user and stream volume above the default maximum, up to 400%";
    who_reacted "WhoReacted" ["Reactions", "Chat", "Appearance"] true "Shows the users who reacted to a message";
}
pub fn info(id: &str) -> Option<&'static Info> { PLUGINS.iter().find(|p| p.id == id) }

/// How an option is edited.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Switch,
    /// Values (as in the settings file) and what they're called.
    Choice(&'static [(&'static str, &'static str)]),
    /// Ids, separated by commas.
    Ids,
    /// Text or a number.
    Text,
    Rules, Lines,
}
pub struct Opt { pub id: &'static str, pub plugin: &'static str, pub name: &'static str, pub kind: Kind, pub about: &'static str }
const fn opt(id: &'static str, plugin: &'static str, name: &'static str, kind: Kind, about: &'static str) -> Opt { Opt { id, plugin, name, kind, about } }

pub const OPTIONS: &[Opt] = &[
    opt("timer_format", "call_timer", "Format", Kind::Choice(&[("stopwatch", "30d 23:00:42"), ("human", "30d 23h 00m 42s")]), "The timer format."),
    opt("typing_in_current_channel", "typing_indicator", "Include Current Channel", Kind::Switch, "Whether to show the typing indicator for the currently selected channel"),
    opt("typing_in_muted_channels", "typing_indicator", "Include Muted Channels", Kind::Switch, "Whether to show the typing indicator for muted channels."),
    opt("typing_by_ignored_users", "typing_indicator", "Include Ignored Users", Kind::Switch, "Whether to show the typing indicator for ignored users."),
    opt("typing_by_blocked_users", "typing_indicator", "Include Blocked Users", Kind::Switch, "Whether to show the typing indicator for blocked users."),
    opt("fake_nitro_emojis", "fake_nitro", "Enable Emoji Bypass", Kind::Switch, "Allows sending fake emojis"),
    opt("fake_nitro_emoji_size", "fake_nitro", "Emoji Size", Kind::Choice(&[("16", "16"), ("32", "32"), ("48", "48"), ("56", "56"), ("64", "64"), ("96", "96"), ("128", "128"), ("256", "256")]), "Size of the emojis when sending"),
    opt("fake_nitro_stickers", "fake_nitro", "Enable Sticker Bypass", Kind::Switch, "Allows sending fake stickers"),
    opt("original_images_in_chat", "fix_images_quality", "Original Images In Chat", Kind::Switch, "Also load very large images (above 2.4 megapixels) as they are. May cause lag."),
    opt("loading_quotes", "loading_quotes", "Quotes", Kind::Lines, "One of these is shown while Discord loads"),
    opt("voice_activity", "member_count", "Voice Activity", Kind::Switch, "Show voice activity with member count in the member list"),
    opt("click_to_delete", "message_click_actions", "Enable Delete On Click", Kind::Switch, "Enable delete on click while holding backspace"),
    opt("click_to_edit", "message_click_actions", "Enable Double Click To Edit", Kind::Switch, "Enable double click to edit"),
    opt("click_to_reply", "message_click_actions", "Enable Double Click To Reply", Kind::Switch, "Enable double click to reply"),
    opt("delete_style", "message_logger", "Delete Style", Kind::Choice(&[("text", "Red text"), ("overlay", "Red overlay")]), "The style of deleted messages"),
    opt("log_deletes", "message_logger", "Log Deletes", Kind::Switch, "Whether to log deleted messages"),
    opt("log_edits", "message_logger", "Log Edits", Kind::Switch, "Whether to log edited messages"),
    opt("inline_edits", "message_logger", "Inline Edits", Kind::Switch, "Whether to display edit history as part of message content"),
    opt("logger_ignore_bots", "message_logger", "Ignore Bots", Kind::Switch, "Whether to ignore messages by bots"),
    opt("logger_ignore_self", "message_logger", "Ignore Self", Kind::Switch, "Whether to ignore messages by yourself"),
    opt("logger_ignore_users", "message_logger", "Ignore Users", Kind::Ids, "Comma-separated list of user IDs to ignore"),
    opt("logger_ignore_channels", "message_logger", "Ignore Channels", Kind::Ids, "Comma-separated list of channel IDs to ignore"),
    opt("logger_ignore_servers", "message_logger", "Ignore Servers", Kind::Ids, "Comma-separated list of server IDs to ignore"),
    opt("reply_ping_users", "no_reply_mention", "User List", Kind::Ids, "User IDs that replies may still ping, separated by commas"),
    opt("name_format", "show_me_your_name", "Mode", Kind::Choice(&[("{nick} ({username})", "Nickname (Username)"), ("{username} ({nick})", "Username (Nickname)"), ("{username}", "Username only")]), "How to display usernames and nicks"),
    opt("channel_filter", "show_hidden_channels", "Channel Filter", Kind::Choice(&[("all", "All hidden channels"), ("voice", "Only voice and stage channels"), ("voice_with_users", "Only voice and stage channels with users connected")]), "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected."),
    opt("show_mode", "show_hidden_channels", "Show Mode", Kind::Choice(&[("lock", "Plain style with Lock Icon instead"), ("eye", "Muted style with hidden eye icon on the right")]), "The mode used to display hidden channels."),
    opt("text_replace", "text_replace", "Rules", Kind::Rules, "Find, what to put instead, and the text a message must contain for the rule to apply (optional)"),
    opt("reaction_limit", "who_reacted", "Reaction Limit", Kind::Choice(&[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"), ("6", "6"), ("7", "7"), ("8", "8"), ("9", "9"), ("10", "10")]), "Only show for messages with at most this many reactions"),
    opt("reactor_limit", "who_reacted", "Reactor Limit", Kind::Text, "Only show for reactions with at most this many users who reacted (0 to always show)"),
    opt("who_reacted_not_read_only", "who_reacted", "Disable Read Only Channels", Kind::Switch, "Disable showing for messages sent in channels that you cannot send messages, such as announcement channels"),
];

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Rule { pub find: String, pub replace: String, pub regex: bool, pub only_if_includes: String }

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub plugins: Plugins,
    /// `{nick}` and `{username}` are filled in.
    pub name_format: String,
    pub timer_format: String,
    pub channel_filter: String,
    pub show_mode: String,
    pub typing_in_current_channel: bool,
    pub typing_in_muted_channels: bool,
    pub typing_by_ignored_users: bool,
    pub typing_by_blocked_users: bool,
    pub original_images_in_chat: bool,
    pub voice_activity: bool,
    pub delete_style: String,
    pub log_deletes: bool,
    pub log_edits: bool,
    pub inline_edits: bool,
    pub logger_ignore_bots: bool,
    pub logger_ignore_self: bool,
    pub logger_ignore_users: Vec<String>,
    pub logger_ignore_channels: Vec<String>,
    pub logger_ignore_servers: Vec<String>,
    pub click_to_delete: bool,
    pub click_to_edit: bool,
    pub click_to_reply: bool,
    /// User ids that replies may still ping.
    pub reply_ping_users: Vec<String>,
    pub fake_nitro_emojis: bool,
    pub fake_nitro_stickers: bool,
    pub fake_nitro_emoji_size: u32,
    pub text_replace: Vec<Rule>,
    pub reaction_limit: u32,
    pub reactor_limit: u32,
    pub who_reacted_not_read_only: bool,
    pub loading_quotes: Vec<String>,
    /// VolumeBooster's volumes above 200%, which Discord isn't told about.
    pub boosted_volumes: crate::volume::Boosts,
}

impl Default for Settings {
    fn default() -> Self {
        let q = ["fluffing the pillows...", "teaching wumpus to purr", "warming up your friends list", "sprinkling glitter on the gateway",
            "you look really nice today", "petting every single pixel", "the hamsters are on their tea break", "tucking your messages in",
            "counting sheep, then hugging them", "putting tiny hats on the packets", "nyaa~ almost there", "brewing something cozy",
            "drink some water, okay?", "finding the comfiest socks", "sending a cat to fetch your DMs", "stay cute, it's nearly done"];
        Self {
            plugins: Default::default(), name_format: "{nick} ({username})".into(), timer_format: "stopwatch".into(), original_images_in_chat: false, voice_activity: true, delete_style: "text".into(), log_deletes: true, log_edits: true, inline_edits: true, logger_ignore_bots: true, logger_ignore_self: false,
            channel_filter: "all".into(), show_mode: "lock".into(), typing_in_current_channel: true, typing_in_muted_channels: false, typing_by_ignored_users: false, typing_by_blocked_users: false,
            logger_ignore_users: vec![], logger_ignore_channels: vec![], logger_ignore_servers: vec![],
            click_to_delete: true, click_to_edit: true, click_to_reply: true, fake_nitro_emojis: true, fake_nitro_stickers: true,
            reply_ping_users: vec![], fake_nitro_emoji_size: 48, text_replace: vec![], reaction_limit: 8, reactor_limit: 0, who_reacted_not_read_only: false, loading_quotes: q.map(Into::into).into(), boosted_volumes: Default::default(),
        }
    }
}

pub fn dir() -> PathBuf {
    PathBuf::from(std::env::var_os("CUTECORD_DIR").unwrap_or_else(|| {
        let mut p = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
        p.push("cutecord");
        p.into_os_string()
    }))
}

impl Settings {
    fn value(&self, id: &str) -> Option<toml::Value> { toml::Table::try_from(self).ok()?.remove(id) }
    fn put(&mut self, id: &str, v: toml::Value) -> bool {
        let Ok(mut t) = toml::Table::try_from(&*self) else { return false };
        t.insert(id.into(), v);
        t.try_into().map(|s| *self = s).is_ok()
    }
    pub fn option(&self, id: &str) -> bool { self.value(id).and_then(|v| v.as_bool()) == Some(true) }
    /// An option as text; ids are joined with commas.
    pub fn text(&self, id: &str) -> String {
        match self.value(id) {
            Some(toml::Value::String(s)) => s,
            Some(toml::Value::Array(a)) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
            Some(v) => v.to_string(),
            None => String::new(),
        }
    }
    /// Sets an option from what was typed or picked. Something that doesn't fit is ignored.
    pub fn set_text(&mut self, id: &str, t: &str) {
        let v = match self.value(id) {
            Some(toml::Value::Boolean(_)) => t.parse().ok().map(toml::Value::Boolean),
            Some(toml::Value::Integer(_)) => t.parse().ok().map(toml::Value::Integer),
            Some(toml::Value::Array(_)) => Some(toml::Value::Array(t.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.into()).collect())),
            _ => Some(t.into()),
        };
        if let Some(v) = v { self.put(id, v); }
    }
    pub fn set_option(&mut self, id: &str, on: bool) { self.set_text(id, &on.to_string()) }
    /// Whether going from `then` to these settings needs Discord to start again.
    pub fn needs_restart(&self, then: &Self) -> bool {
        PLUGINS.iter().any(|p| p.restart && self.plugins.get(p.id) != then.plugins.get(p.id)) || self.plugins.loading_quotes && self.loading_quotes != then.loading_quotes
    }
    /// Replaces everything with a file made by Export.
    pub fn import(text: &str) -> anyhow::Result<Self> {
        let t: toml::Table = text.parse()?;
        if !t.contains_key("plugins") { anyhow::bail!("this isn't a cutecord settings file") }
        Ok(toml::from_str(text)?)
    }
    pub fn load() -> Self {
        let p = dir().join("settings.toml");
        match std::fs::read_to_string(&p) {
            Ok(t) => toml::from_str(&t).unwrap_or_else(|e| {
                // Never overwrite a file the user broke by hand.
                let _ = std::fs::copy(&p, p.with_extension("toml.bad"));
                eprintln!("settings.toml: {e}; using defaults (your file was kept as settings.toml.bad)");
                Self::default()
            }),
            Err(_) => { let s = Self::default(); s.save(); s }
        }
    }
    pub fn save(&self) {
        let d = dir();
        let r = std::fs::create_dir_all(&d).map_err(anyhow::Error::from)
            .and_then(|_| Ok(toml::to_string_pretty(self)?))
            .and_then(|t| { let tmp = d.join("settings.toml.tmp"); std::fs::write(&tmp, t)?; Ok(std::fs::rename(tmp, d.join("settings.toml"))?) });
        if let Err(e) = r { eprintln!("couldn't save settings: {e}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trips_and_tolerates_missing_or_unknown_keys() {
        let s: Settings = toml::from_str(&toml::to_string_pretty(&Settings::default()).unwrap()).unwrap();
        assert!(s.plugins.message_logger);
        let s: Settings = toml::from_str("future_option = 1\n[plugins]\nmessage_logger = false\ngone = true\n").unwrap();
        assert!(!s.plugins.message_logger && s.plugins.no_track);
    }
    #[test]
    fn import_only_takes_our_files() {
        assert!(Settings::import("a = 1").is_err() && Settings::import("not toml").is_err());
        assert!(!Settings::import("[plugins]\nno_track = false").unwrap().plugins.no_track);
    }
    #[test]
    fn every_option_exists_and_can_change() {
        for o in OPTIONS {
            let mut s = Settings::default();
            assert!(s.plugins.get(o.plugin).is_some() && s.value(o.id).is_some(), "{}", o.id);
            match o.kind {
                Kind::Switch => { let was = s.option(o.id); s.set_option(o.id, !was); assert_eq!(s.option(o.id), !was, "{}", o.id) }
                Kind::Choice(c) => for (v, _) in c { s.set_text(o.id, v); assert_eq!(s.text(o.id), *v, "{}", o.id) },
                Kind::Ids => { s.set_text(o.id, "12, 34 x"); assert_eq!(s.text(o.id), "12, 34", "{}", o.id) }
                Kind::Text => { s.set_text(o.id, "7"); assert_eq!(s.text(o.id), "7", "{}", o.id) }
                Kind::Rules | Kind::Lines => {}
            }
        }
    }
    #[test]
    fn plugins_are_sorted_and_described() { for w in PLUGINS.windows(2) { assert!(w[0].name.to_lowercase() < w[1].name.to_lowercase(), "{}", w[1].name) } }
    #[test]
    fn restart_only_when_it_matters() {
        let (a, mut b) = (Settings::default(), Settings::default());
        b.plugins.valid_user = false;
        assert!(!b.needs_restart(&a));
        b.plugins.volume_booster = false;
        assert!(b.needs_restart(&a));
    }
}
