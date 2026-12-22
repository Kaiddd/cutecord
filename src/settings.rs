//! Settings: one TOML file, one switch per plugin, plus each plugin's options.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

macro_rules! plugins {
    ($($id:ident, $name:literal, $group:literal, $default:literal, $desc:literal;)*) => {
        #[derive(Serialize, Deserialize, Clone, Debug)]
        #[serde(default)]
        pub struct Plugins { $(pub $id: bool),* }
        impl Default for Plugins { fn default() -> Self { Self { $($id: $default),* } } }
        /// (id, name, group, description)
        pub const PLUGINS: &[(&str, &str, &str, &str)] = &[$((stringify!($id), $name, $group, $desc)),*];
        impl Plugins {
            pub fn get(&self, id: &str) -> Option<bool> { match id { $(stringify!($id) => Some(self.$id),)* _ => None } }
            pub fn set(&mut self, id: &str, on: bool) { match id { $(stringify!($id) => self.$id = on,)* _ => {} } }
        }
    };
}

plugins! {
    message_logger, "MessageLogger", "Messages", true, "Keep deleted messages and edit history";
    no_reply_mention, "NoReplyMention", "Messages", true, "Replies don't ping by default";
    valid_reply, "ValidReply", "Messages", true, "Show replies whose original was deleted";
    valid_user, "ValidUser", "Messages", true, "Resolve <@unknown-user> mentions";
    message_click_actions, "MessageClickActions", "Messages", true, "Double-click a message to reply, or to edit your own. Backspace + click deletes";
    text_replace, "TextReplace", "Messages", true, "Apply your find/replace rules when sending";
    fake_nitro, "FakeNitro", "Messages", true, "Send any emoji or sticker as a link";
    message_tools, "MessageTools", "Messages", true, "ViewRaw, CopyFileContents, WhoReacted, VoiceDownload";
    show_hidden_channels, "ShowHiddenChannels", "Servers", true, "List channels you can't open, with details";
    member_count, "MemberCount", "Servers", true, "Member and online counts; opens ServerInfo";
    typing_indicator, "TypingIndicator", "Servers", true, "Mark channels where someone is typing";
    force_owner_crown, "ForceOwnerCrown", "Servers", true, "Crown next to the server owner";
    show_hidden_things, "ShowHiddenThings", "Servers", true, "Mark timed-out members";
    show_me_your_name, "ShowMeYourName", "People", true, "Show usernames next to nicknames";
    platform_indicators, "PlatformIndicators", "People", true, "Show desktop, web and mobile in the status line";
    user_voice_show, "UserVoiceShow", "People", true, "Show which voice channel someone is in";
    volume_booster, "VolumeBooster", "People", true, "Raise a user's or stream's volume up to 400%, on this PC only (after a restart)";
    user_tools, "UserTools", "People", true, "CopyUserURLs, ViewIcons, ViewRaw for users";
    sort_friend_requests, "SortFriendRequests", "People", true, "Newest friend requests first";
    disable_call_idle, "DisableCallIdle", "App", true, "Don't get kicked out of a call for being alone in it (after a restart)";
    no_track, "NoTrack", "App", true, "Block analytics, metrics and crash uploads";
    phoenix_access, "PhoenixAccess", "Client", true, "Open the native client on accounts outside its rollout (no change if yours is in it)";
    experiments, "Experiments", "App", true, "Unlock Discord's own experiment and developer pages";
    loading_quotes, "LoadingQuotes", "App", true, "Cuter loading lines (after a restart)";
    disable_hardware_acceleration, "DisableHardwareAcceleration", "Client", false, "Decode videos and screenshares on the CPU (after a restart)";
}

/// Switches that belong to a plugin: (id, plugin, name, description)
pub const OPTIONS: &[(&str, &str, &str, &str)] = &[
    ("logger_ignore_bots", "message_logger", "Ignore bots", "Don't keep messages that bots delete or edit"),
    ("logger_ignore_self", "message_logger", "Ignore yourself", "Don't keep your own deleted and edited messages"),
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
    pub logger_ignore_bots: bool,
    pub logger_ignore_self: bool,
    /// User ids that replies may still ping.
    pub reply_ping_users: Vec<String>,
    pub fake_nitro_emoji_size: u32,
    pub text_replace: Vec<Rule>,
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
            plugins: Default::default(), name_format: "{nick} ({username})".into(), logger_ignore_bots: false, logger_ignore_self: false,
            reply_ping_users: vec![], fake_nitro_emoji_size: 48, text_replace: vec![], loading_quotes: q.map(Into::into).into(), boosted_volumes: Default::default(),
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
    fn option_mut(&mut self, id: &str) -> Option<&mut bool> { Some(match id { "logger_ignore_bots" => &mut self.logger_ignore_bots, "logger_ignore_self" => &mut self.logger_ignore_self, _ => return None }) }
    pub fn option(&self, id: &str) -> bool { self.clone().option_mut(id).is_some_and(|b| *b) }
    pub fn set_option(&mut self, id: &str, on: bool) { if let Some(b) = self.option_mut(id) { *b = on } }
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
    fn every_option_exists() {
        for (o, p, ..) in OPTIONS { let mut s = Settings::default(); s.set_option(o, true); assert!(s.option(o) && s.plugins.get(p).is_some(), "{o}") }
    }
    #[test]
    fn groups_fit_in_one_message() {
        assert!(PLUGINS.iter().map(|p| p.2).collect::<std::collections::HashSet<_>>().len() <= 5);
        for (_, _, g, d) in PLUGINS { assert!(PLUGINS.iter().filter(|p| p.2 == *g).count() <= 25 && d.len() <= 100) }
    }
}
