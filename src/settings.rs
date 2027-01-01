//! Settings: one TOML file, one switch per plugin, plus each plugin's options.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub struct Info {
    pub id: &'static str,
    pub name: &'static str,
    pub tags: &'static [&'static str],
    pub restart: bool,
    pub about: &'static str,
}

macro_rules! plugins {
    ($($id:ident $name:literal [$($tag:literal),*] $($restart:ident)? $about:literal;)*) => {
        #[derive(Serialize, Deserialize, Clone, Debug)]
        #[serde(default)]
        pub struct Plugins { $(pub $id: bool),* }
        impl Default for Plugins { fn default() -> Self { Self { $($id: ON.contains(&stringify!($id))),* } } }
        pub const PLUGINS: &[Info] = &[$(Info { id: stringify!($id), name: $name, tags: &[$($tag),*], restart: !stringify!($($restart)?).is_empty(), about: $about }),*];
        impl Plugins {
            pub fn get(&self, id: &str) -> Option<bool> { match id { $(stringify!($id) => Some(self.$id),)* _ => None } }
            pub fn set(&mut self, id: &str, on: bool) { match id { $(stringify!($id) => self.$id = on,)* _ => {} } }
        }
    };
}

// Names, descriptions and tags as in Vencord, where the plugin comes from there. `restart`: takes effect when Discord starts.
plugins! {
    anonymise_file_names "AnonymiseFileNames" ["Privacy", "Utility"] "Anonymise uploaded file names";
    call_timer "CallTimer" ["Voice", "Utility"] "Adds a timer to vcs";
    clear_urls "ClearURLs" ["Privacy", "Utility"] "Automatically removes tracking elements from URLs you send";
    color_sighted "ColorSighted" ["Appearance", "Accessibility"] restart "Removes the colorblind-friendly icons from statuses, just like 2015-2017 Discord";
    copy_file_contents "CopyFileContents" ["Utility"] restart "Adds a button to text file attachments to copy their contents";
    copy_user_urls "CopyUserURLs" ["Utility", "Friends"] "Adds a 'Copy User URL' option to the user context menu.";
    disable_call_idle "DisableCallIdle" ["Voice", "Utility"] restart "Disables automatically getting kicked from a DM voice call after 3 minutes and being moved to an AFK voice channel.";
    disable_hardware_acceleration "DisableHardwareAcceleration" ["Client"] restart "Decode videos and screenshares on the CPU. Discord removed this setting in its native client.";
    edit_messages "EditMessages" ["Chat", "Fun"] "Edit what other people's messages say, only on your screen. Right-click a message to do it. Gone when Discord restarts.";
    experiments "Experiments" ["Developers", "Utility"] restart "Enable Access to Experiments & other dev-only features in Discord!";
    fake_nitro "FakeNitro" ["Emotes", "Appearance", "Customisation", "Chat"] "Allows you to send fake emojis/stickers, use nitro themes, and stream in nitro quality";
    favorite_emoji_first "FavoriteEmojiFirst" ["Emotes", "Customisation"] restart "Puts your favorite emoji first in the emoji autocomplete.";
    fix_images_quality "FixImagesQuality" ["Media", "Appearance"] "Improves quality of images by loading them at their original resolution";
    force_owner_crown "ForceOwnerCrown" ["Roles", "Appearance", "Servers"] restart "Force the owner crown next to usernames even if the server is large.";
    i_love_spam "iLoveSpam" ["Utility", "Chat"] "Do not hide messages from 'likely spammers'";
    keep_current_channel "KeepCurrentChannel" ["Utility", "Organisation"] "Attempt to navigate to the channel you were in before switching accounts or loading Discord.";
    loading_quotes "LoadingQuotes" ["Appearance", "Fun", "Customisation"] restart "Replace Discords loading quotes";
    member_count "MemberCount" ["Servers", "Utility"] "Shows the number of online members, total members, and users in voice channels on the server — in the member list and tooltip.";
    message_click_actions "MessageClickActions" ["Chat", "Shortcuts"] "Hold Backspace and click to delete, double click to edit/reply";
    message_logger "MessageLogger" ["Chat", "Utility"] "Temporarily logs deleted and edited messages.";
    no_f1 "NoF1" ["Utility"] restart "Disables F1 help bind.";
    no_onboarding_delay "NoOnboardingDelay" ["Utility", "Servers"] restart "Skips the slow and annoying onboarding delay";
    no_profile_themes "NoProfileThemes" ["Appearance"] "Completely removes Nitro profile themes from everyone but yourself";
    no_reply_mention "NoReplyMention" ["Chat", "Notifications"] "Disables reply pings by default";
    no_track "NoTrack" [] restart "Disable Discord's tracking (analytics/'science'), metrics and Sentry crash reporting";
    no_unblock_to_jump "NoUnblockToJump" ["Utility"] restart "Allows you to jump to messages of blocked or ignored users and likely spammers without unblocking them";
    override_forum_defaults "OverrideForumDefaults" ["Servers", "Organisation", "Customisation"] "Allows you to override default forum layout/sort order. you can still change it on a per-channel basis";
    permission_free_will "PermissionFreeWill" ["Servers", "Roles"] restart "Disables the client-side restrictions for channel permission management.";
    phoenix_access "PhoenixAccess" ["Client"] restart "Opens the native client on accounts outside its rollout. Changes nothing if yours is in it.";
    platform_indicators "PlatformIndicators" ["Appearance"] "Adds platform indicators (Desktop, Mobile, Web...) to users";
    relationship_notifier "RelationshipNotifier" ["Friends", "Notifications"] "Notifies you when a friend, group chat, or server removes you.";
    role_color_everywhere "RoleColorEverywhere" ["Roles", "Appearance"] restart "Adds the top role color anywhere possible";
    server_info "ServerInfo" ["Servers", "Utility"] "Allows you to view info about a server";
    show_hidden_channels "ShowHiddenChannels" ["Servers", "Utility"] "Shows hidden channels. Discord heavily limited this functionality. More info in the plugin settings.";
    show_hidden_things "ShowHiddenThings" ["Servers", "Utility"] restart "Displays various hidden & moderator-only things regardless of permissions.";
    show_me_your_name "ShowMeYourName" ["Appearance", "Customisation"] restart "Display usernames next to nicks, or no nicks at all";
    silent_message_toggle "SilentMessageToggle" ["Chat", "Utility"] restart "Adds a button to the chat bar to toggle sending a silent message.";
    silent_typing "SilentTyping" ["Chat", "Privacy"] "Hide that you are typing";
    sort_friend_requests "SortFriendRequests" ["Friends", "Organisation"] "Sorts friend requests by date of receipt";
    spotify_crack "SpotifyCrack" ["Media", "Utility", "Activity"] restart "Free listen along, no auto-pausing in voice chat, and allows activity to continue playing when idling";
    text_replace "TextReplace" ["Chat", "Customisation", "Utility"] "Replace text in your messages. You can find pre-made rules in the #textreplace-rules channel in Vencord's Server";
    translate "Translate" ["Chat", "Utility"] restart "Translate messages with Google Translate, DeepL or Kagi.";
    typing_indicator "TypingIndicator" ["Notifications", "Appearance", "Servers"] "Adds an indicator if someone is typing on a channel.";
    unindent "Unindent" ["Chat", "Utility"] "Trims leading indentation from codeblocks";
    unsuppress_embeds "UnsuppressEmbeds" ["Chat", "Utility"] "Allows you to unsuppress embeds in messages";
    user_voice_show "UserVoiceShow" ["Voice", "Appearance", "Friends"] "Shows an indicator when a user is in a Voice Channel";
    valid_reply "ValidReply" ["Chat", "Utility"] "Fixes \"Message could not be loaded\" upon hovering over the reply";
    valid_user "ValidUser" ["Chat", "Utility"] "Fix mentions for unknown users showing up as '@unknown-user' (hover over a mention to fix it)";
    view_icons "ViewIcons" ["Media", "Servers", "Appearance"] "Makes avatars and banners in user profiles clickable, adds View Icon/Banner/Avatar Decoration entries in the user, server and group channel context menu.";
    view_raw "ViewRaw" ["Chat", "Developers"] restart "Copy and view the raw content/data of any message, channel or guild";
    voice_download "VoiceDownload" ["Voice", "Media"] restart "Adds a download to voice messages.";
    voice_messages "VoiceMessages" ["Voice"] restart "Allows you to send voice messages like on mobile. To do so, click the plus button next to the message box and click Record Voice Message";
    volume_booster "VolumeBooster" ["Voice", "Utility"] restart "Allows you to set the user and stream volume above the default maximum";
    who_reacted "WhoReacted" ["Reactions", "Chat", "Appearance"] "Renders the avatars of users who reacted to a message";
}
/// On before anybody changed anything. Like in Vencord that's only what's needed: without PhoenixAccess an account outside Discord's rollout
/// doesn't get to the settings to turn it on.
const ON: &[&str] = &["no_track", "phoenix_access"];
/// Always on, like in Vencord.
pub const REQUIRED: &[&str] = &["no_track"];
pub fn info(id: &str) -> Option<&'static Info> {
    PLUGINS.iter().find(|p| p.id == id)
}

/// How an option is edited.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Switch,
    /// Values (as in the settings file) and what they're called.
    Choice(&'static [(&'static str, &'static str)]),
    /// The same, in a row to slide along.
    Slider(&'static [(&'static str, &'static str)]),
    /// Ids, separated by commas.
    Ids,
    /// Text or a number.
    Text,
    Rules,
    Lines,
    /// Translate: a button for the window with its languages.
    Languages,
}
pub struct Opt {
    pub id: &'static str,
    pub plugin: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub about: &'static str,
}
const fn opt(id: &'static str, plugin: &'static str, name: &'static str, kind: Kind, about: &'static str) -> Opt {
    Opt { id, plugin, name, kind, about }
}

/// FakeNitro's picture sizes.
const SIZES: Kind = Kind::Choice(&[
    ("16", "16px"),
    ("32", "32px"),
    ("48", "48px"),
    ("56", "56px"),
    ("64", "64px"),
    ("96", "96px"),
    ("128", "128px"),
    ("160", "160px"),
    ("256", "256px"),
    ("512", "512px"),
    ("1024", "1024px"),
]);

pub const AUTO_TRANSLATE: &str =
    "Automatically translate your messages before sending. You can also Shift+click or right-click the translate button to toggle this";

pub const OPTIONS: &[Opt] = &[
    opt("anonymise_method", "anonymise_file_names", "Method", Kind::Choice(&[("random", "Random Characters"), ("consistent", "Consistent"), ("timestamp", "Timestamp")]), "Anonymising method"),
    opt("anonymise_length", "anonymise_file_names", "Randomised Length", Kind::Text, "Random characters length"),
    opt("anonymise_name", "anonymise_file_names", "Consistent", Kind::Text, "Consistent filename"),
    opt("silent_message_persist", "silent_message_toggle", "Persist State", Kind::Switch, "Whether to persist the state of the silent message toggle when changing channels"),
    opt("silent_message_auto_disable", "silent_message_toggle", "Auto Disable", Kind::Switch, "Automatically disable the silent message toggle again after sending one"),
    opt("silent_typing_except", "silent_typing", "Show Typing In", Kind::Ids, "Comma-separated list of channel IDs to always show typing in"),
    opt("timer_format", "call_timer", "Format", Kind::Choice(&[("stopwatch", "30d 23:00:42"), ("human", "30d 23h 00m 42s")]), "The timer format. This can be any valid moment.js format"),
    opt("timer_in_card", "call_timer", "Show In Hover Card", Kind::Switch, "Show how long a user has been connected when hovering over them in a voice channel"),
    opt("typing_in_current_channel", "typing_indicator", "Include Current Channel", Kind::Switch, "Whether to show the typing indicator for the currently selected channel"),
    opt("typing_in_muted_channels", "typing_indicator", "Include Muted Channels", Kind::Switch, "Whether to show the typing indicator for muted channels."),
    opt("typing_by_ignored_users", "typing_indicator", "Include Ignored Users", Kind::Switch, "Whether to show the typing indicator for ignored users."),
    opt("typing_by_blocked_users", "typing_indicator", "Include Blocked Users", Kind::Switch, "Whether to show the typing indicator for blocked users."),
    opt("typing_mode", "typing_indicator", "Indicator Mode", Kind::Choice(&[("both", "Avatars and animated dots"), ("dots", "Animated dots"), ("avatars", "Avatars")]), "How should the indicator be displayed?"),
    opt("fake_nitro_emojis", "fake_nitro", "Enable Emoji Bypass", Kind::Switch, "Allows sending fake emojis (also bypasses missing permission to use custom emojis)"),
    opt("fake_nitro_emoji_size", "fake_nitro", "Emoji Size", SIZES, "Size of the emojis when sending"),
    opt("fake_nitro_transform_emojis", "fake_nitro", "Transform Emojis", Kind::Switch, "Whether to transform fake emojis into real ones"),
    opt("fake_nitro_stickers", "fake_nitro", "Enable Sticker Bypass", Kind::Switch, "Allows sending fake stickers (also bypasses missing permission to use stickers)"),
    opt("fake_nitro_sticker_size", "fake_nitro", "Sticker Size", SIZES, "Size of the stickers when sending"),
    opt("fake_nitro_transform_stickers", "fake_nitro", "Transform Stickers", Kind::Switch, "Whether to transform fake stickers into real ones"),
    opt("fake_nitro_transform_compound", "fake_nitro", "Transform Compound Sentence", Kind::Switch, "Whether to transform fake stickers and emojis in compound sentences (sentences with more content than just the fake emoji or sticker link)"),
    opt("fake_nitro_stream_quality", "fake_nitro", "Enable Stream Quality Bypass", Kind::Switch, "Allow streaming in nitro quality"),
    opt("fake_nitro_links", "fake_nitro", "Use Hyper Links", Kind::Switch, "Whether to use hyperlinks when sending fake emojis and stickers"),
    opt("fake_nitro_link_text", "fake_nitro", "Hyper Link Text", Kind::Text, "What text the hyperlink should use. {{NAME}} will be replaced with the emoji/sticker name."),
    opt("fake_nitro_no_embed_check", "fake_nitro", "Disable Embed Permission Check", Kind::Switch, "Whether to disable the embed permission check when sending fake emojis and stickers"),
    opt("request_dates", "sort_friend_requests", "Show Dates", Kind::Switch, "Show dates on friend requests"),
    opt("no_spotify_auto_pause", "spotify_crack", "No Spotify Auto Pause", Kind::Switch, "Disable Spotify auto-pause"),
    opt("keep_spotify_activity_on_idle", "spotify_crack", "Keep Spotify Activity On Idle", Kind::Switch, "Keep Spotify activity playing when idling"),
    opt("original_images_in_chat", "fix_images_quality", "Original Images In Chat", Kind::Switch, "Also load the original image in Chat. WARNING: Read the caveats above"),
    opt("loading_event_quotes", "loading_quotes", "Replace Events", Kind::Switch, "Should this plugin also apply during events with special event themed quotes? (e.g. Halloween)"),
    opt("loading_preset_quotes", "loading_quotes", "Enable Plugin Preset Quotes", Kind::Switch, "Enable the quotes preset by this plugin"),
    opt("loading_discord_quotes", "loading_quotes", "Enable Discord Preset Quotes", Kind::Switch, "Enable Discord's preset quotes (including event quotes, during events)"),
    opt("loading_quotes", "loading_quotes", "Additional Quotes", Kind::Lines, "Additional custom quotes to possibly appear, separated by the below delimiter"),
    opt("loading_delimiter", "loading_quotes", "Additional Quotes Delimiter", Kind::Text, "Delimiter for additional quotes"),
    opt("count_in_tooltip", "member_count", "Tool Tip", Kind::Switch, "Show member count on the server tooltip"),
    opt("count_in_list", "member_count", "Member List", Kind::Switch, "Show member count in the member list"),
    opt("voice_activity", "member_count", "Voice Activity", Kind::Switch, "Show voice activity with member count in the member list"),
    opt("click_to_delete", "message_click_actions", "Enable Delete On Click", Kind::Switch, "Enable delete on click while holding backspace"),
    opt("click_to_edit", "message_click_actions", "Enable Double Click To Edit", Kind::Switch, "Enable double click to edit"),
    opt("click_to_reply", "message_click_actions", "Enable Double Click To Reply", Kind::Switch, "Enable double click to reply"),
    opt("click_needs_modifier", "message_click_actions", "Require Modifier", Kind::Switch, "Only do double click actions when shift/ctrl is held"),
    opt("delete_style", "message_logger", "Delete Style", Kind::Choice(&[("text", "Red text"), ("overlay", "Red overlay"), ("cutecord", "Small note (cutecord)")]), "The style of deleted messages"),
    opt("log_deletes", "message_logger", "Log Deletes", Kind::Switch, "Whether to log deleted messages"),
    opt("collapse_deleted", "message_logger", "Collapse Deleted", Kind::Switch, "Whether to collapse deleted messages, similar to blocked messages"),
    opt("log_edits", "message_logger", "Log Edits", Kind::Switch, "Whether to log edited messages"),
    opt("log_attachments", "message_logger", "Log Deleted Attachments", Kind::Switch, "Whether to log deleted attachments"),
    opt("inline_edits", "message_logger", "Inline Edits", Kind::Switch, "Whether to display edit history as part of message content"),
    opt("logger_ignore_bots", "message_logger", "Ignore Bots", Kind::Switch, "Whether to ignore messages by bots"),
    opt("logger_ignore_self", "message_logger", "Ignore Self", Kind::Switch, "Whether to ignore messages by yourself"),
    opt("logger_ignore_users", "message_logger", "Ignore Users", Kind::Ids, "Comma-separated list of user IDs to ignore"),
    opt("logger_ignore_channels", "message_logger", "Ignore Channels", Kind::Ids, "Comma-separated list of channel IDs to ignore"),
    opt("logger_ignore_servers", "message_logger", "Ignore Guilds", Kind::Ids, "Comma-separated list of guild IDs to ignore"),
    opt("disable_analytics", "no_track", "Disable Analytics", Kind::Switch, "Block Discord's tracking analytics"),
    opt("allow_badge_tracking", "no_track", "Allow Badge Tracking", Kind::Switch, "Still send the events needed for badges to track your progress (eg: hours played, hours streamed)"),
    opt("default_layout", "override_forum_defaults", "Default Layout", Kind::Choice(&[("1", "List"), ("2", "Gallery")]), "Which layout to use as default"),
    opt("default_sort_order", "override_forum_defaults", "Default Sort Order", Kind::Choice(&[("0", "Recently Active"), ("1", "Date Posted")]), "Which sort order to use as default"),
    opt("free_will_lockout", "permission_free_will", "Lockout", Kind::Switch, "Bypass the permission lockout prevention (\"Pretty sure you don't want to do this\")"),
    opt("free_will_onboarding", "permission_free_will", "Onboarding", Kind::Switch, "Bypass the onboarding requirements (\"Making this change will make your server incompatible [...]\")"),
    opt("platform_in_list", "platform_indicators", "List", Kind::Switch, "Show indicators in the member list"),
    opt("platform_as_badges", "platform_indicators", "Badges", Kind::Switch, "Show indicators in user profiles, as badges"),
    opt("platform_in_messages", "platform_indicators", "Messages", Kind::Switch, "Show indicators inside messages"),
    opt("color_mobile_indicator", "platform_indicators", "Color Mobile Indicator", Kind::Switch, "Whether to make the mobile indicator match the color of the user status."),
    opt("reply_ping_users", "no_reply_mention", "User List", Kind::Ids, "List of user ids to allow or exempt pings for (separated by commas or spaces)"),
    opt("reply_ping_roles", "no_reply_mention", "Role List", Kind::Ids, "List of role ids to allow or exempt pings for (separated by commas or spaces)"),
    opt("reply_ping_listed", "no_reply_mention", "Should Ping Listed", Kind::Choice(&[("false", "Do not ping the listed users / roles"), ("true", "Only ping the listed users / roles")]), "Behaviour"),
    opt("inverse_shift_reply", "no_reply_mention", "Inverse Shift Reply", Kind::Switch, "Invert Discord's shift replying behaviour (enable to make shift reply mention user)"),
    opt("relation_notices", "relationship_notifier", "Notices", Kind::Switch, "Also show a notice at the top of your screen when removed (use this if you don't want to miss any notifications)."),
    opt("relation_offline", "relationship_notifier", "Offline Removals", Kind::Switch, "Notify you when starting discord if you were removed while offline."),
    opt("relation_friends", "relationship_notifier", "Friends", Kind::Switch, "Notify when a friend removes you"),
    opt("relation_requests", "relationship_notifier", "Friend Request Cancels", Kind::Switch, "Notify when a friend request is cancelled"),
    opt("relation_servers", "relationship_notifier", "Servers", Kind::Switch, "Notify when removed from a server"),
    opt("relation_groups", "relationship_notifier", "Groups", Kind::Switch, "Notify when removed from a group chat"),
    opt("role_chat_mentions", "role_color_everywhere", "Chat Mentions", Kind::Switch, "Show role colors in chat mentions (including in the message box)"),
    opt("role_member_list", "role_color_everywhere", "Member List", Kind::Switch, "Show role colors in member list role headers"),
    opt("role_voice_users", "role_color_everywhere", "Voice Users", Kind::Switch, "Show role colors in the voice chat user list"),
    opt("role_reactors_list", "role_color_everywhere", "Reactors List", Kind::Switch, "Show role colors in the reactors list"),
    opt("role_poll_results", "role_color_everywhere", "Poll Results", Kind::Switch, "Show role colors in the poll results"),
    opt("role_messages", "role_color_everywhere", "Color Chat Messages", Kind::Switch, "Color chat messages based on the author's role color"),
    opt("role_message_saturation", "role_color_everywhere", "Message Saturation", Kind::Slider(&[("0", "0"), ("10", "10"), ("20", "20"), ("30", "30"), ("40", "40"), ("50", "50"), ("60", "60"), ("70", "70"), ("80", "80"), ("90", "90"), ("100", "100")]), "Intensity of message coloring."),
    opt("name_mode", "show_me_your_name", "Mode", Kind::Choice(&[("user-nick", "Username then nickname"), ("nick-user", "Nickname then username"), ("user", "Username only"), ("nick", "Nickname only")]), "How to display usernames and nicks"),
    opt("friend_nicknames", "show_me_your_name", "Friend Nicknames", Kind::Choice(&[("dms", "Show friend nicknames only in direct messages"), ("always", "Prefer friend nicknames over server nicknames"), ("fallback", "Prefer server nicknames over friend nicknames")]), "How to prioritise friend nicknames over server nicknames"),
    opt("display_names", "show_me_your_name", "Display Names", Kind::Switch, "Use display names in place of usernames"),
    opt("names_in_replies", "show_me_your_name", "In Replies", Kind::Switch, "Also apply functionality to reply previews"),
    opt("channel_filter", "show_hidden_channels", "Channel Filter", Kind::Choice(&[("all", "All hidden channels"), ("voice", "Only voice and stage channels"), ("voice_with_users", "Only voice and stage channels with users connected")]), "Which hidden channels to show. Other hidden channels only show their name and topic if Discord didn't hide them, but in voice channels you can still see who's connected."),
    opt("show_mode", "show_hidden_channels", "Show Mode", Kind::Choice(&[("lock", "Plain style with Lock Icon instead"), ("eye", "Muted style with hidden eye icon on the right")]), "The mode used to display hidden channels."),
    opt("show_timeouts", "show_hidden_things", "Show Timeouts", Kind::Switch, "Show member timeout icons in chat."),
    opt("show_invites_paused", "show_hidden_things", "Show Invites Paused", Kind::Switch, "Show the invites paused tooltip in the server list."),
    opt("show_mod_view", "show_hidden_things", "Show Mod View", Kind::Switch, "Show the member mod view context menu item in all servers."),
    opt("text_replace", "text_replace", "Rules", Kind::Rules, "Find, what to put instead, and the text a message must contain for the rule to apply (optional)"),
    opt("voice_in_profile", "user_voice_show", "Show In User Profile Modal", Kind::Switch, "Show a user's Voice Channel indicator in their profile next to the name"),
    opt("voice_in_member_list", "user_voice_show", "Show In Member List", Kind::Switch, "Show a user's Voice Channel indicator in the member and DMs list"),
    opt("voice_in_messages", "user_voice_show", "Show In Messages", Kind::Switch, "Show a user's Voice Channel indicator in messages"),
    opt("translate_service", "translate", "Service", Kind::Choice(&[("google","Google Translate"), ("deepl","DeepL Free — API key required"), ("deepl-pro","DeepL Pro — API key required"), ("kagi","Kagi Translate — API key required")]), "Translation provider"),
    opt("deepl_api_key", "translate", "DeepL API Key", Kind::Text, "Your DeepL API key (from deepl.com/your-account)"),
    opt("kagi_session", "translate", "Kagi Session", Kind::Text, "Your Kagi session token (from kagi.com/settings?p=user_details)"),
    opt("auto_translate", "translate", "Auto Translate", Kind::Switch, AUTO_TRANSLATE),
    opt("show_auto_translate_tooltip", "translate", "Show Auto Translate Tooltip", Kind::Switch, "Show a tooltip on the chat bar button when a message is auto-translated"),
    opt("manage_translate", "translate", "Customize translation languages & Auto-Translate", Kind::Languages, ""),
    opt("raw_click", "view_raw", "Click Method", Kind::Choice(&[("Left", "Left Click to view the raw content."), ("Right", "Right click to view the raw content.")]), "Change the button to view the raw content/data of any message."),
    opt("raw_message_menu", "view_raw", "Message Context Menu", Kind::Switch, "Show in message context menu"),
    opt("raw_sort", "view_raw", "Sort Keys", Kind::Switch, "Alphabetically sort the keys of the raw data."),
    opt("raw_strip", "view_raw", "Strip Sensitive Data", Kind::Switch, "Remove sensitive data from the raw data, such as your email and phone number."),
    opt("icon_format", "view_icons", "Format", Kind::Choice(&[("webp", "webp"), ("png", "png"), ("jpg", "jpg")]), "Choose the image format to use for non-animated images. Animated images will always use .webp"),
    opt("volume_multiplier", "volume_booster", "Volume Multiplier", Kind::Slider(&[("1.0", "1"), ("1.5", "1.5"), ("2.0", "2"), ("2.5", "2.5"), ("3.0", "3"), ("3.5", "3.5"), ("4.0", "4"), ("4.5", "4.5"), ("5.0", "5")]), "Volume Multiplier"),
    opt("who_reacted_clickable", "who_reacted", "Clickable Avatars", Kind::Switch, "While this is enabled, clicking a reacting user's avatar will open their profile instead of adding the reaction"),
    opt("reaction_limit", "who_reacted", "Reaction Limit", Kind::Slider(&[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"), ("6", "6"), ("7", "7"), ("8", "8"), ("9", "9"), ("10", "10")]), "Only show for messages with at most this many reactions"),
    opt("reactor_limit", "who_reacted", "Reactor Limit", Kind::Text, "Only show for reactions with at most this many users who reacted (0 to always show)"),
    opt("who_reacted_not_read_only", "who_reacted", "Disable Read Only Channels", Kind::Switch, "Disable showing for messages sent in channels that you cannot send messages, such as announcement channels"),
    opt("icon_size", "view_icons", "Image Size", Kind::Choice(&[("128", "128"), ("256", "256"), ("512", "512"), ("1024", "1024"), ("2048", "2048"), ("4096", "4096")]), "The image size to use"),
];

/// Vencord's Notification Settings. They belong to no plugin.
pub const NOTIFICATIONS: &[Opt] = &[
    opt("notification_style", "", "Notification Style", Kind::Choice(&[("not-focused", "Only use Desktop notifications when Discord is not focused"), ("always", "Always use Desktop notifications"), ("never", "Always use cutecord notifications")]), "Some plugins may show you notifications. These come in two styles:\n\u{2014} cutecord Notifications: These are in-app notifications\n\u{2014} Desktop Notifications: Native Desktop notifications (like when you get a ping)"),
    opt("notification_position", "", "Notification Position", Kind::Choice(&[("bottom-right", "Bottom Right"), ("top-right", "Top Right")]), ""),
    opt("notification_timeout", "", "Notification Timeout", Kind::Slider(&[("0", "0s"), ("1000", "1s"), ("2500", "2.5s"), ("5000", "5s"), ("10000", "10s"), ("20000", "20s")]), "Set to 0s to never automatically time out"),
    opt("notification_log", "", "Notification Log Limit", Kind::Slider(&[("0", "0"), ("25", "25"), ("50", "50"), ("75", "75"), ("100", "100"), ("200", "\u{221e}")]), "The amount of notifications to save in the log until old ones are removed. Set to 0 to disable Notification log and \u{221e} to never automatically remove old Notifications"),
];
pub fn option(id: &str) -> Option<&'static Opt> {
    OPTIONS.iter().chain(NOTIFICATIONS).find(|o| o.id == id)
}

/// LoadingQuotes' own.
pub const QUOTES: &[&str] = &[
    "fluffing the pillows...",
    "teaching wumpus to purr",
    "warming up your friends list",
    "sprinkling glitter on the gateway",
    "you look really nice today",
    "petting every single pixel",
    "the hamsters are on their tea break",
    "tucking your messages in",
    "counting sheep, then hugging them",
    "putting tiny hats on the packets",
    "nyaa~ almost there",
    "brewing something cozy",
    "drink some water, okay?",
    "finding the comfiest socks",
    "sending a cat to fetch your DMs",
    "stay cute, it's nearly done",
];

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Rule {
    pub name: String,
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub only_if_includes: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub plugins: Plugins,
    /// Plugins with a star, which come first in the list.
    pub favorites: Vec<String>,
    /// Used to be `name_format`, a text like `{nick} ({username})`.
    #[serde(alias = "name_format", deserialize_with = "mode")]
    pub name_mode: String,
    pub friend_nicknames: String,
    pub display_names: bool,
    pub names_in_replies: bool,
    pub timer_format: String,
    pub timer_in_card: bool,
    pub default_layout: u32,
    pub default_sort_order: u32,
    pub channel_filter: String,
    pub show_mode: String,
    pub platform_in_list: bool,
    pub platform_in_messages: bool,
    pub platform_as_badges: bool,
    pub color_mobile_indicator: bool,
    pub voice_in_profile: bool,
    pub voice_in_member_list: bool,
    pub voice_in_messages: bool,
    pub typing_mode: String,
    pub typing_in_current_channel: bool,
    pub typing_in_muted_channels: bool,
    pub typing_by_ignored_users: bool,
    pub typing_by_blocked_users: bool,
    pub original_images_in_chat: bool,
    pub anonymise_method: String,
    pub anonymise_length: u32,
    pub anonymise_name: String,
    pub silent_message_persist: bool,
    pub silent_message_auto_disable: bool,
    pub silent_message_button: bool,
    pub silent_typing_except: Vec<String>,
    pub count_in_tooltip: bool,
    pub count_in_list: bool,
    pub voice_activity: bool,
    pub relation_notices: bool,
    pub relation_offline: bool,
    pub relation_friends: bool,
    pub relation_requests: bool,
    pub relation_servers: bool,
    pub relation_groups: bool,
    pub notification_style: String,
    pub notification_position: String,
    /// In milliseconds.
    pub notification_timeout: u32,
    pub notification_log: u32,
    pub role_chat_mentions: bool,
    pub role_member_list: bool,
    pub role_voice_users: bool,
    pub role_reactors_list: bool,
    pub role_poll_results: bool,
    pub role_messages: bool,
    pub role_message_saturation: u32,
    pub show_timeouts: bool,
    pub show_invites_paused: bool,
    pub show_mod_view: bool,
    pub delete_style: String,
    pub log_deletes: bool,
    pub collapse_deleted: bool,
    pub log_edits: bool,
    pub log_attachments: bool,
    pub inline_edits: bool,
    pub logger_ignore_bots: bool,
    pub logger_ignore_self: bool,
    pub logger_ignore_users: Vec<String>,
    pub logger_ignore_channels: Vec<String>,
    pub logger_ignore_servers: Vec<String>,
    pub click_to_delete: bool,
    pub click_to_edit: bool,
    pub click_to_reply: bool,
    pub click_needs_modifier: bool,
    /// Who replies may still ping, or, with `reply_ping_listed` off, may not.
    pub reply_ping_users: Vec<String>,
    pub reply_ping_roles: Vec<String>,
    pub reply_ping_listed: bool,
    pub inverse_shift_reply: bool,
    pub fake_nitro_emojis: bool,
    pub fake_nitro_stickers: bool,
    pub fake_nitro_emoji_size: u32,
    pub fake_nitro_sticker_size: u32,
    pub fake_nitro_transform_emojis: bool,
    pub fake_nitro_transform_stickers: bool,
    pub fake_nitro_transform_compound: bool,
    pub fake_nitro_stream_quality: bool,
    pub fake_nitro_no_embed_check: bool,
    pub fake_nitro_links: bool,
    pub request_dates: bool,
    pub no_spotify_auto_pause: bool,
    pub keep_spotify_activity_on_idle: bool,
    pub fake_nitro_link_text: String,
    pub text_replace: Vec<Rule>,
    pub translate_service: String,
    pub received_input: String,
    pub received_output: String,
    pub sent_input: String,
    pub sent_output: String,
    pub auto_translate: bool,
    pub show_auto_translate_tooltip: bool,
    pub dismissed_auto_translate_alert: bool,
    // The provider's credentials have their own local storage and never go in an export.
    #[serde(skip)]
    pub deepl_api_key: String,
    #[serde(skip)]
    pub kagi_session: String,
    /// Off in Vencord, which also has a button on messages. This is the only way to it here.
    pub raw_click: String,
    pub raw_message_menu: bool,
    /// Vencord's "plugin UI elements": whether the buttons over messages are there.
    pub raw_button: bool,
    pub history_button: bool,
    pub translate_button: bool,
    pub translate_chat_button: bool,
    pub raw_sort: bool,
    pub raw_strip: bool,
    pub icon_format: String,
    pub icon_size: u32,
    /// WhoReacted's, for the avatars in reactions.
    pub who_reacted_clickable: bool,
    pub reaction_limit: u32,
    pub reactor_limit: u32,
    pub who_reacted_not_read_only: bool,
    pub loading_event_quotes: bool,
    pub loading_preset_quotes: bool,
    pub loading_discord_quotes: bool,
    pub loading_quotes: Vec<String>,
    pub loading_delimiter: String,
    /// Not `auto_update`: that was on by default in 1.0.0 and 1.0.1, so files have it without anybody having chosen it.
    pub update_without_asking: bool,
    pub disable_analytics: bool,
    /// On in Vencord. Off here until somebody asks for it, since it sends something again.
    pub allow_badge_tracking: bool,
    pub free_will_lockout: bool,
    pub free_will_onboarding: bool,
    pub volume_multiplier: f32,
    /// FakeNitro's gradient theme, which Discord isn't told about.
    pub gradient: Option<crate::gradient::Gradient>,
    /// VolumeBooster's volumes above 200%, which Discord isn't told about.
    pub boosted_volumes: crate::volume::Boosts,
}

/// ShowMeYourName's mode, also from what it was before.
fn mode<'a, D: serde::Deserializer<'a>>(d: D) -> Result<String, D::Error> {
    let t = String::deserialize(d)?;
    Ok(match (t.find("{username}"), t.find("{nick}")) {
        (Some(u), Some(n)) if n < u => "nick-user",
        (Some(_), Some(_)) => "user-nick",
        (Some(_), None) => "user",
        (None, Some(_)) => "nick",
        _ => &t,
    }
    .into())
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            anonymise_method: "random".into(),
            anonymise_length: 7,
            anonymise_name: "image".into(),
            silent_message_persist: false,
            silent_message_auto_disable: true,
            silent_message_button: true,
            silent_typing_except: vec![],
            plugins: Default::default(),
            favorites: vec![],
            name_mode: "user-nick".into(),
            friend_nicknames: "dms".into(),
            display_names: false,
            names_in_replies: false,
            timer_format: "stopwatch".into(),
            timer_in_card: true,
            original_images_in_chat: false,
            count_in_tooltip: true,
            count_in_list: true,
            voice_activity: true,
            relation_notices: false,
            relation_offline: true,
            relation_friends: true,
            relation_requests: true,
            relation_servers: true,
            relation_groups: true,
            notification_style: "not-focused".into(),
            notification_position: "bottom-right".into(),
            notification_timeout: 5000,
            notification_log: 50,
            role_chat_mentions: true,
            role_member_list: true,
            role_voice_users: true,
            role_reactors_list: true,
            role_poll_results: true,
            role_messages: false,
            role_message_saturation: 30,
            show_timeouts: true,
            show_invites_paused: true,
            show_mod_view: true,
            delete_style: "text".into(),
            log_deletes: true,
            collapse_deleted: false,
            log_edits: true,
            log_attachments: true,
            inline_edits: true,
            logger_ignore_bots: true,
            logger_ignore_self: false,
            default_layout: 1,
            default_sort_order: 0,
            channel_filter: "all".into(),
            show_mode: "lock".into(),
            platform_in_list: true,
            platform_in_messages: true,
            platform_as_badges: true,
            color_mobile_indicator: true,
            voice_in_profile: true,
            voice_in_member_list: true,
            voice_in_messages: true,
            typing_mode: "both".into(),
            typing_in_current_channel: true,
            typing_in_muted_channels: false,
            typing_by_ignored_users: false,
            typing_by_blocked_users: false,
            logger_ignore_users: vec![],
            logger_ignore_channels: vec![],
            logger_ignore_servers: vec![],
            click_to_delete: true,
            click_to_edit: true,
            click_to_reply: true,
            click_needs_modifier: false,
            fake_nitro_emojis: true,
            fake_nitro_stickers: true,
            fake_nitro_sticker_size: 160,
            fake_nitro_transform_emojis: true,
            fake_nitro_transform_stickers: true,
            fake_nitro_transform_compound: false,
            fake_nitro_stream_quality: true,
            fake_nitro_no_embed_check: false,
            request_dates: false,
            no_spotify_auto_pause: true,
            keep_spotify_activity_on_idle: false,
            fake_nitro_links: true,
            fake_nitro_link_text: "{{NAME}}".into(),
            reply_ping_users: vec![],
            reply_ping_roles: vec![],
            reply_ping_listed: true,
            inverse_shift_reply: false,
            fake_nitro_emoji_size: 48,
            translate_service: "google".into(),
            received_input: "auto".into(),
            received_output: "en".into(),
            sent_input: "auto".into(),
            sent_output: "en".into(),
            auto_translate: false,
            show_auto_translate_tooltip: true,
            dismissed_auto_translate_alert: false,
            deepl_api_key: String::new(),
            kagi_session: String::new(),
            text_replace: vec![Rule::default(), Rule { regex: true, ..Default::default() }],
            raw_click: "Left".into(),
            raw_message_menu: false,
            raw_button: true,
            history_button: true,
            translate_button: true,
            translate_chat_button: true,
            raw_sort: true,
            raw_strip: true,
            icon_format: "webp".into(),
            icon_size: 1024,
            who_reacted_clickable: true,
            reaction_limit: 8,
            reactor_limit: 0,
            who_reacted_not_read_only: false,
            loading_event_quotes: true,
            loading_preset_quotes: true,
            loading_discord_quotes: false,
            loading_quotes: vec![],
            loading_delimiter: "|".into(),
            update_without_asking: false,
            disable_analytics: true,
            allow_badge_tracking: false,
            free_will_lockout: true,
            free_will_onboarding: true,
            volume_multiplier: 2.,
            gradient: None,
            boosted_volumes: Default::default(),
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

#[cfg(test)]
impl Settings {
    /// Most plugins at work, for tests of how they behave together.
    pub fn busy() -> Self {
        let mut s = Self::default();
        for p in PLUGINS {
            let off = ["anonymise_file_names", "clear_urls", "disable_hardware_acceleration", "fake_nitro", "i_love_spam", "no_profile_themes"];
            let too = ["override_forum_defaults", "role_color_everywhere", "silent_typing", "unindent", "unsuppress_embeds", "relationship_notifier"];
            s.plugins.set(p.id, !off.contains(&p.id) && !too.contains(&p.id))
        }
        s
    }
}
impl Settings {
    fn value(&self, id: &str) -> Option<toml::Value> {
        match id {
            "deepl_api_key" => Some(self.deepl_api_key.as_str().into()),
            "kagi_session" => Some(self.kagi_session.as_str().into()),
            _ => toml::Table::try_from(self).ok()?.remove(id),
        }
    }
    fn put(&mut self, id: &str, v: toml::Value) -> bool {
        let Ok(mut t) = toml::Table::try_from(&*self) else { return false };
        t.insert(id.into(), v);
        let Ok(updated) = t.try_into::<Self>() else { return false };
        self.replace_settings(updated);
        true
    }
    // Backups and the settings file never contain provider credentials.
    pub fn replace_settings(&mut self, mut updated: Self) {
        updated.deepl_api_key = std::mem::take(&mut self.deepl_api_key);
        updated.kagi_session = std::mem::take(&mut self.kagi_session);
        *self = updated;
    }
    pub fn languages(&self, id: &str) -> &'static [(&'static str, &'static str)] {
        let list = crate::plugins::translate::languages(&self.translate_service);
        if id.ends_with("_input") {
            list
        } else {
            &list[1..]
        }
    }
    /// Whether what's typed for an option is of no use.
    pub fn bad(&self, id: &str, t: &str) -> bool {
        matches!(self.value(id), Some(toml::Value::Integer(_))) && !t.is_empty() && t.parse::<u32>().is_err()
    }
    pub fn option(&self, id: &str) -> bool {
        self.value(id).and_then(|v| v.as_bool()) == Some(true)
    }
    /// An option as text; ids are joined with commas, quotes with what the user picked for it.
    pub fn text(&self, id: &str) -> String {
        if id == "loading_quotes" {
            return self.loading_quotes.join(&self.loading_delimiter);
        }
        match self.value(id) {
            Some(toml::Value::String(s)) => s,
            Some(toml::Value::Array(a)) => a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
            Some(v) => v.to_string(),
            None => String::new(),
        }
    }
    /// Sets an option from what was typed or picked. Something that doesn't fit is ignored.
    pub fn set_text(&mut self, id: &str, t: &str) {
        match id {
            "deepl_api_key" => {
                self.deepl_api_key = t.into();
                return;
            }
            "kagi_session" => {
                self.kagi_session = t.into();
                return;
            }
            "translate_service" if self.translate_service != t => {
                let (from, to) = crate::plugins::translate::defaults(t);
                self.translate_service = t.into();
                (self.received_input, self.sent_input) = (from.into(), from.into());
                (self.received_output, self.sent_output) = (to.into(), to.into());
                return;
            }
            _ => {}
        }
        if id == "loading_quotes" || id == "loading_delimiter" {
            let (all, by) = if id == "loading_quotes" { (t.to_string(), self.loading_delimiter.clone()) } else { (self.text("loading_quotes"), t.to_string()) };
            self.loading_quotes = if all.is_empty() {
                vec![]
            } else if by.is_empty() {
                vec![all]
            } else {
                all.split(&by).map(Into::into).collect()
            };
            self.loading_delimiter = by;
            return;
        }
        let v = match self.value(id) {
            Some(toml::Value::Boolean(_)) => t.parse().ok().map(toml::Value::Boolean),
            Some(toml::Value::Integer(_)) => if t.is_empty() { Some(0) } else { t.parse().ok() }.map(toml::Value::Integer),
            Some(toml::Value::Float(_)) => t.parse().ok().map(toml::Value::Float),
            Some(toml::Value::Array(_)) => {
                Some(toml::Value::Array(t.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.into()).collect()))
            }
            _ => Some(t.into()),
        };
        if let Some(v) = v {
            self.put(id, v);
        }
    }
    pub fn set_option(&mut self, id: &str, on: bool) {
        self.set_text(id, &on.to_string())
    }
    /// Whether going from `then` to these settings needs Discord to start again.
    pub fn needs_restart(&self, then: &Self) -> bool {
        !self.restarts(then).is_empty()
    }
    /// The plugins that do.
    pub fn restarts(&self, then: &Self) -> Vec<&'static str> {
        let (a, b) = (self.starts(), then.starts());
        PLUGINS
            .iter()
            .filter(|p| p.restart && self.plugins.get(p.id) != then.plugins.get(p.id) || a.iter().zip(&b).any(|(a, b)| a.0 == p.id && a != b))
            .map(|p| p.name)
            .collect()
    }
    /// MessageLogger: whether deleted messages are drawn in red, which needs code in Discord.
    pub fn red_deletes(&self) -> bool {
        self.plugins.message_logger && self.delete_style != "cutecord"
    }
    pub fn colored_messages(&self) -> bool {
        self.plugins.role_color_everywhere && self.role_messages
    }
    /// CallTimer: people in voice channels have a card even without anything to show there.
    pub fn times_on_cards(&self) -> bool {
        self.plugins.call_timer && self.timer_in_card
    }
    /// PlatformIndicators: phones on avatars in the colour of the status.
    pub fn colored_phones(&self) -> bool {
        self.plugins.platform_indicators && self.color_mobile_indicator
    }
    /// Options that only matter when Discord starts, as text, with their plugin. Those of plugins that are off don't count.
    fn starts(&self) -> [(&'static str, String); 9] {
        let p = &self.plugins;
        let t = |x: &dyn std::fmt::Debug| format!("{x:?}");
        [
            (
                "loading_quotes",
                t(&p.loading_quotes.then_some((self.loading_event_quotes, self.loading_preset_quotes, self.loading_discord_quotes, &self.loading_quotes))),
            ),
            ("sort_friend_requests", t(&(p.sort_friend_requests && self.request_dates))),
            ("spotify_crack", t(&p.spotify_crack.then_some((self.no_spotify_auto_pause, self.keep_spotify_activity_on_idle)))),
            ("fake_nitro", t(&p.fake_nitro.then_some(self.fake_nitro_stream_quality))),
            ("message_logger", t(&(p.message_logger.then_some(self.collapse_deleted), self.red_deletes()))),
            ("role_color_everywhere", t(&self.colored_messages())),
            ("permission_free_will", t(&p.permission_free_will.then_some((self.free_will_lockout, self.free_will_onboarding)))),
            ("volume_booster", t(&p.volume_booster.then_some(self.volume_multiplier))),
            ("show_hidden_things", t(&p.show_hidden_things.then_some((self.show_timeouts, self.show_invites_paused, self.show_mod_view)))),
        ]
    }
    pub fn at_start(&self) -> String {
        format!("{:?}", self.starts())
    }
    /// Replaces everything with a file made by Export.
    pub fn import(text: &str) -> anyhow::Result<Self> {
        let t: toml::Table = text.parse()?;
        if !t.contains_key("plugins") {
            anyhow::bail!("this isn't a cutecord settings file")
        }
        let mut s: Self = toml::from_str(text)?;
        s.old_choices();
        Ok(s)
    }
    pub fn load() -> Self {
        let p = dir().join("settings.toml");
        match std::fs::read_to_string(&p) {
            // The presets used to be saved as the user's own quotes.
            Ok(t) => toml::from_str(&t)
                .map(|mut s: Self| {
                    if s.loading_quotes == QUOTES {
                        s.loading_quotes.clear()
                    }
                    s.old_choices();
                    s.deepl_api_key = crate::translate::private::load("deepl_api_key");
                    s.kagi_session = crate::translate::private::load("kagi_session");
                    s
                })
                .unwrap_or_else(|e| {
                    // Never overwrite a file the user broke by hand.
                    let _ = std::fs::copy(&p, p.with_extension("toml.bad"));
                    eprintln!("settings.toml: {e}; using defaults (your file was kept as settings.toml.bad)");
                    Self::default()
                }),
            Err(_) => {
                let s = Self::default();
                s.save();
                s
            }
        }
    }
    /// The note was the default once, before there was red like in Vencord. Whoever wants it now picks it.
    fn old_choices(&mut self) {
        if self.delete_style == "note" {
            self.delete_style = "text".into()
        }
        // NoTrack could be turned off as a whole once. Whoever did wanted Discord's analytics to go through.
        if !self.plugins.no_track {
            (self.plugins.no_track, self.disable_analytics) = (true, false)
        }
    }
    pub fn save(&self) {
        let d = dir();
        let r = std::fs::create_dir_all(&d).map_err(anyhow::Error::from).and_then(|_| Ok(toml::to_string_pretty(self)?)).and_then(|t| {
            let tmp = d.join("settings.toml.tmp");
            std::fs::write(&tmp, t)?;
            Ok(std::fs::rename(tmp, d.join("settings.toml"))?)
        });
        if let Err(e) = r {
            eprintln!("couldn't save settings: {e}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trips_and_tolerates_missing_or_unknown_keys() {
        let s: Settings = toml::from_str(&toml::to_string_pretty(&Settings::busy()).unwrap()).unwrap();
        assert!(s.plugins.message_logger);
        let s: Settings = toml::from_str("future_option = 1\n[plugins]\nmessage_logger = false\ngone = true\n").unwrap();
        assert!(!s.plugins.message_logger && s.plugins.no_track);
        let mut s: Settings = toml::from_str("delete_style = \"note\"").unwrap();
        s.old_choices();
        assert_eq!(s.delete_style, "text");
        let mut s: Settings = toml::from_str("[plugins]\nno_track = false").unwrap();
        s.old_choices();
        assert!(s.plugins.no_track && !s.disable_analytics);
    }
    #[test]
    fn plugins_start_off() {
        let s = Settings::default();
        let on: Vec<_> = PLUGINS.iter().map(|p| p.id).filter(|p| s.plugins.get(p) == Some(true)).collect();
        assert_eq!(on, ["no_track", "phoenix_access"]);
        assert!(s.disable_analytics && !s.update_without_asking);
        // Whoever has a file keeps what's in it.
        assert!(toml::from_str::<Settings>("[plugins]\nmessage_logger = true").unwrap().plugins.message_logger)
    }
    #[test]
    fn import_only_takes_our_files() {
        assert!(Settings::import("a = 1").is_err() && Settings::import("not toml").is_err());
        let on = |v: &str| Settings::import(&format!("[plugins]\nvalid_user = {v}")).unwrap().plugins.valid_user;
        assert!(on("true") && !on("false"));
    }
    #[test]
    fn every_option_exists_and_can_change() {
        for o in OPTIONS.iter().chain(NOTIFICATIONS) {
            let mut s = Settings::default();
            assert!((o.plugin.is_empty() || s.plugins.get(o.plugin).is_some()) && (o.kind == Kind::Languages || s.value(o.id).is_some()), "{}", o.id);
            match o.kind {
                Kind::Switch => {
                    let was = s.option(o.id);
                    s.set_option(o.id, !was);
                    assert_eq!(s.option(o.id), !was, "{}", o.id)
                }
                Kind::Choice(c) | Kind::Slider(c) => {
                    for (v, _) in c {
                        s.set_text(o.id, v);
                        assert_eq!(s.text(o.id), *v, "{}", o.id)
                    }
                }
                Kind::Ids => {
                    s.set_text(o.id, "12, 34 x");
                    assert_eq!(s.text(o.id), "12, 34", "{}", o.id)
                }
                Kind::Languages => {}
                Kind::Text => {
                    let v = if s.text(o.id).parse::<u32>().is_ok() { "7" } else { "some text" };
                    s.set_text(o.id, v);
                    assert_eq!(s.text(o.id), v, "{}", o.id)
                }
                Kind::Lines => {
                    s.set_text(o.id, "a|b c|");
                    assert_eq!((s.text(o.id).as_str(), s.loading_quotes.len()), ("a|b c|", 3));
                    s.set_text("loading_delimiter", "b");
                    assert_eq!(s.loading_quotes, ["a|", " c|"]);
                    s.set_text(o.id, "");
                    assert!(s.loading_quotes.is_empty())
                }
                Kind::Rules => {}
            }
        }
    }
    #[test]
    fn plugins_are_sorted_and_described() {
        for w in PLUGINS.windows(2) {
            assert!(w[0].name.to_lowercase() < w[1].name.to_lowercase(), "{}", w[1].name)
        }
    }
    #[test]
    fn old_name_formats_become_modes() {
        let load = |t: &str| toml::from_str::<Settings>(t).unwrap().name_mode;
        assert_eq!(load(""), "user-nick");
        for (old, new) in [
            ("{nick} ({username})", "nick-user"),
            ("{username} ({nick})", "user-nick"),
            ("{username}", "user"),
            ("{nick}", "nick"),
            ("{username} aka {nick}", "user-nick"),
        ] {
            assert_eq!(load(&format!("name_format = \"{old}\"")), new)
        }
        assert_eq!(load("name_mode = \"nick\""), "nick");
    }
    #[test]
    fn restart_only_when_it_matters() {
        let (a, mut b) = (Settings::busy(), Settings::busy());
        b.plugins.valid_user = false;
        assert!(!b.needs_restart(&a));
        b.free_will_lockout = false;
        assert_eq!(b.restarts(&a), ["PermissionFreeWill"]);
        let mut a = b.clone();
        b.plugins.volume_booster = false;
        assert!(b.needs_restart(&a));
        a.plugins.volume_booster = false;
        b.volume_multiplier = 3.;
        assert!(!b.needs_restart(&a));
    }
}
