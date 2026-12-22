//! Who made the plugins, from Vencord's sources. Nothing is asked of Discord about them, so the
//! plugin window has the first letters of their names where Vencord's has their avatars.
use crate::settings::{Info, PLUGINS, REQUIRED};

const ME: &str = "Kaiddd";
/// A plugin's authors; Vencord shows the first six.
pub fn of(plugin: &str) -> &'static [&'static str] {
    match plugin {
        "call_timer" | "message_click_actions" => &["V"],
        "color_sighted" | "permission_free_will" => &["lewisakura"],
        "copy_file_contents" => &["Obsidian", "Nuckyz"],
        "copy_user_urls" => &["castdrian"],
        "disable_call_idle" | "keep_current_channel" => &["Nuckyz"],
        "experiments" => &["Megumin", "V", "Nickyux", "BanTheNons", "Nuckyz"],
        "fake_nitro" => &["ArjixWasTaken", "D3SOX", "V", "fawn", "Captain", "Nuckyz", "AutumnVN", "sadan"],
        "favorite_emoji_first" => &["Syncxv", "V"],
        "fix_images_quality" => &["Nuckyz", "V"],
        "force_owner_crown" => &["D3SOX", "Nickyux"],
        "loading_quotes" => &["V", "KraXen72", "UlyssesZhan"],
        "member_count" => &["V", "Commandtechno", "Apexo"],
        "message_logger" => &["rushii", "V", "AutumnVN", "Nickyux", "Kyuuhachi", "sadan", "f3tch"],
        "no_f1" => &["Cynosphere"],
        "no_onboarding_delay" => &["nekohaxx"],
        "no_reply_mention" => &["DustyAngel47", "rae", "pylix", "outfoxxed"],
        "no_track" => &["Cynosphere", "V", "Nuckyz", "arrow", "Cramber"],
        "no_unblock_to_jump" => &["rini"],
        "platform_indicators" => &["kemo", "sunnie", "Nuckyz", "V"],
        "role_color_everywhere" => &["King Fish", "lewisakura", "AutumnVN", "Kyuuhachi", "jamesbt365"],
        "server_info" => &["V", "Nuckyz"],
        "show_hidden_channels" => &["BigDuck", "Average React Enjoyer", "D3SOX", "V", "Nuckyz", "Nickyux", "rini"],
        "show_hidden_things" => &["Dolfies"],
        "show_me_your_name" => &["rini", "TheKodeToad", "rae"],
        "sort_friend_requests" => &["Megumin"],
        "text_replace" => &["AutumnVN", "TheKodeToad"],
        "typing_indicator" => &["Nuckyz", "fawn", "Sqaaakoi"],
        "user_voice_show" => &["Nuckyz", "LordElias"],
        "valid_reply" => &["newwares"],
        "valid_user" => &["V", "Dolfies"],
        "view_icons" => &["V", "TheKodeToad", "Nuckyz", "verticalsync."],
        "view_raw" => &["King Fish", "V", "rad", "lillith <3"],
        "voice_download" => &["puv"],
        "voice_messages" => &["V", "Vap0r1ze", "Nickyux"],
        "volume_booster" => &["Nuckyz", "sadan"],
        "who_reacted" => &["V", "Kanna", "newwares", "paige", "BioTomateDE"],
        // cutecord's own.
        _ => &[ME],
    }
}
/// Everything somebody worked on, with what can't be turned off last.
pub fn plugins(author: &str) -> Vec<&'static Info> {
    let mut all: Vec<_> = PLUGINS.iter().filter(|p| of(p.id).contains(&author)).collect();
    all.sort_by_key(|p| REQUIRED.contains(&p.id));
    all
}
/// Whether that's one of Vencord's.
pub fn vencord(author: &str) -> bool { author != ME }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_our_own_plugins_are_ours() {
        assert_eq!(plugins(ME).iter().map(|p| p.id).collect::<Vec<_>>(), ["disable_hardware_acceleration", "edit_messages", "phoenix_access"]);
        assert_eq!(plugins("Cynosphere").iter().map(|p| p.id).collect::<Vec<_>>(), ["no_f1", "no_track"]);
    }
}
