//! Who made the plugins: the user of this repository, and the others in Vencord's sources. Their names and avatars come from Discord like in Vencord: when a
//! plugin's window opens, one after the other, and each only once.
use crate::{
    settings::{Info, PLUGINS, REQUIRED},
    state::Json,
};
use serde_json::Value;

pub const ME: &str = "Kaede";
const TANISH: &str = "BSTaipan";
/// A plugin's authors; Vencord shows the first six.
pub fn of(plugin: &str) -> &'static [&'static str] {
    match plugin {
        "call_timer" | "message_click_actions" => &[ME],
        "anonymise_file_names" => &["fawn"],
        "clear_urls" => &["adryd", "thororen"],
        "i_love_spam" => &["botato", "nyako"],
        "no_profile_themes" => &["TheKodeToad"],
        "silent_message_toggle" => &["Nuckyz", "CatNoir"],
        "silent_typing" => &[ME, "rini", "Im_Banana"],
        "color_sighted" | "permission_free_will" => &["lewisakura"],
        "copy_file_contents" => &["Obsidian", "Nuckyz"],
        "copy_user_urls" => &["castdrian"],
        "disable_call_idle" | "keep_current_channel" => &["Nuckyz"],
        "experiments" => &["Megumin", ME, "Nickyux", "BanTheNons", "Nuckyz"],
        "fake_nitro" => &["ArjixWasTaken", "D3SOX", ME, "fawn", "Captain", "Nuckyz", "AutumnVN", "sadan"],
        "favorite_emoji_first" => &["Syncxv", ME],
        "fix_images_quality" => &["Nuckyz", ME],
        "force_owner_crown" => &["D3SOX", "Nickyux"],
        "loading_quotes" => &[ME, "KraXen72", "UlyssesZhan"],
        "member_count" => &[ME, "Commandtechno", "Apexo"],
        "message_logger" => &["rushii", ME, "AutumnVN", "Nickyux", "Kyuuhachi", "sadan", "f3tch"],
        "no_f1" => &["Cynosphere"],
        "no_onboarding_delay" => &["nekohaxx"],
        "no_reply_mention" => &["DustyAngel47", "rae", "pylix", "outfoxxed"],
        "no_track" => &["Cynosphere", ME, "Nuckyz", "arrow", "Cramber"],
        "no_unblock_to_jump" => &["rini"],
        "override_forum_defaults" => &["Inbestigator", TANISH],
        "platform_indicators" => &["kemo", "sunnie", "Nuckyz", ME],
        "relationship_notifier" => &["nick"],
        "role_color_everywhere" => &["King Fish", "lewisakura", "AutumnVN", "Kyuuhachi", "jamesbt365"],
        "server_info" => &[ME, "Nuckyz"],
        "show_hidden_channels" => &["BigDuck", "Average React Enjoyer", "D3SOX", ME, "Nuckyz", "Nickyux", "rini"],
        "show_hidden_things" => &["Dolfies"],
        "show_me_your_name" => &["rini", "TheKodeToad", "rae"],
        "sort_friend_requests" => &["Megumin"],
        "spotify_crack" => &["Cynosphere", "Nuckyz"],
        "text_replace" => &["AutumnVN", "TheKodeToad"],
        "translate" => &["V", "AshtonMemer", "koish1"],
        "typing_indicator" => &["Nuckyz", "fawn", "Sqaaakoi"],
        "unsuppress_embeds" => &["rad", "HypedDomi", TANISH],
        "user_voice_show" => &["Nuckyz", "LordElias"],
        "valid_reply" => &["newwares"],
        "valid_user" => &[ME, "Dolfies"],
        "view_icons" => &[ME, "TheKodeToad", "Nuckyz", "verticalsync."],
        "view_raw" => &["King Fish", ME, "rad", "lillith <3"],
        "voice_download" => &["puv"],
        "voice_messages" => &[ME, "Vap0r1ze", "Nickyux"],
        "volume_booster" => &["Nuckyz", "sadan"],
        "who_reacted" => &[ME, "Kanna", "newwares", "paige", "BioTomateDE"],
        // cutecord's own.
        _ => &[ME],
    }
}
/// The same as a list of one, as long as somebody by that name made anything.
pub fn only(author: &str) -> &'static [&'static str] {
    PLUGINS.iter().find_map(|p| of(p.id).iter().position(|a| *a == author).map(|n| &of(p.id)[n..=n])).unwrap_or(&[])
}
/// Whose account that is. Some are credited by name only.
pub fn id(author: &str) -> Option<u64> {
    Some(match author {
        ME => 1492642701320126504,
        TANISH => 439355779401646081,
        "botato" => 440990343899643943,
        "nyako" => 118437263754395652,
        "Im_Banana" => 635250116688871425,
        "thororen" => 848339671629299742,
        "Apexo" => 228548952687902720,
        "ArjixWasTaken" => 674710789138939916,
        "arrow" => 958158495302176778,
        "AshtonMemer" => 373657230530052099,
        "AutumnVN" => 393694671383166998,
        "Average React Enjoyer" => 1004904120056029256,
        "BanTheNons" => 460478012794863637,
        "BigDuck" => 1024588272623681609,
        "BioTomateDE" => 1383525574508679228,
        "Captain" => 347366054806159360,
        "castdrian" => 224617799434108928,
        "Commandtechno" => 296776625432035328,
        "Cramber" => 342564015974907914,
        "Cynosphere" => 150745989836308480,
        "D3SOX" => 201052085641281538,
        "Dolfies" => 852892297661906993,
        "DustyAngel47" => 714583473804935238,
        "f3tch" => 1016388460929626174,
        "fawn" => 336678828233588736,
        "jamesbt365" => 158567567487795200,
        "Kanna" => 317728561106518019,
        "kemo" => 715746190813298788,
        "King Fish" => 499400512559382538,
        "koish1" => 291089948709486593,
        "KraXen72" => 379304073515499530,
        "Kyuuhachi" => 236588665420251137,
        "lewisakura" => 96269247411400704,
        "lillith <3" => 799319081723232267,
        "LordElias" => 319460781567639554,
        "Megumin" => 545581357812678656,
        "nekohaxx" => 1176270221628153886,
        "newwares" => 421405303951851520,
        "nick" => 347884694408265729,
        "Nickyux" => 427146305651998721,
        "Nuckyz" => 235834946571337729,
        "Obsidian" => 683171006717755446,
        "outfoxxed" => 837425748435796060,
        "paige" => 1375697625864601650,
        "puv" => 469441552251355137,
        "pylix" => 492949202121261067,
        "rad" => 610945092504780823,
        "rae" => 1398136199503282277,
        "rushii" => 295190422244950017,
        "sadan" => 521819891141967883,
        "Sqaaakoi" => 259558259491340288,
        "sunnie" => 406028027768733696,
        "Syncxv" => 549244932213309442,
        "TheKodeToad" => 706152404072267788,
        "UlyssesZhan" => 586808226058862623,
        "V" => 343383572805058560,
        "Vap0r1ze" => 454072114492866560,
        "verticalsync." => 1207087393929171095,
        _ => return None,
    })
}
/// What Discord says about an author. Empty for those it doesn't know.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Person {
    pub name: Option<String>,
    pub picture: String,
    /// Known once their own window was open.
    pub links: Option<Links>,
}
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Links {
    pub site: Option<String>,
    pub github: Option<String>,
}
impl Person {
    pub fn new(name: Option<String>, id: u64, avatar: Option<&str>) -> Self {
        let picture = match avatar {
            Some(a) => format!("https://cdn.discordapp.com/avatars/{id}/{a}.png?size=80"),
            None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (id >> 22) % 6),
        };
        Self { name, picture, links: None }
    }
}
/// The site and the GitHub account on a profile.
pub fn links(profile: &Value) -> Links {
    let of = |kind: &str| {
        profile
            .list("connected_accounts")
            .iter()
            .find(|a| a.s("type") == Some(kind))
            .and_then(|a| a.s("name"))
            // They become part of a link.
            .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c)))
            .map(str::to_string)
    };
    Links { site: of("domain"), github: of("github") }
}
/// Everything somebody worked on, with what can't be turned off last.
pub fn plugins(author: &str) -> Vec<&'static Info> {
    let mut all: Vec<_> = PLUGINS.iter().filter(|p| of(p.id).contains(&author)).collect();
    all.sort_by_key(|p| REQUIRED.contains(&p.id));
    all
}
/// Whether that's one of Vencord's.
pub fn vencord(author: &str) -> bool {
    ![ME, TANISH].contains(&author)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authors_with_and_without_accounts() {
        let all: std::collections::BTreeSet<_> = PLUGINS.iter().flat_map(|p| of(p.id).iter().copied()).collect();
        let names = ["CatNoir", "HypedDomi", "Inbestigator", "adryd", "rini"];
        assert_eq!(all.iter().copied().filter(|a| id(a).is_none()).collect::<Vec<_>>(), names);
        let ids: std::collections::BTreeSet<_> = all.iter().filter_map(|a| id(a)).collect();
        assert_eq!(ids.len() + names.len(), all.len());
    }
    #[test]
    fn links_come_from_the_profile() {
        let p = serde_json::json!({ "connected_accounts": [{ "type": "steam", "name": "x" }, { "type": "github", "name": "an-a" }, { "type": "domain", "name": "a.example/../b" }, { "type": "domain", "name": "b.example" }] });
        assert_eq!(links(&p), Links { site: None, github: Some("an-a".into()) });
        assert_eq!(links(&Value::Null), Links::default());
        assert_eq!(Person::new(None, 0, None).picture, "https://cdn.discordapp.com/embed/avatars/0.png");
    }
    #[test]
    fn everybody_has_their_plugins() {
        let mine: Vec<_> = plugins(ME).iter().map(|p| p.id).collect();
        assert!(
            ["disable_hardware_acceleration", "edit_messages", "phoenix_access", "member_count", "message_logger"].iter().all(|p| mine.contains(p))
                && !mine.contains(&"no_f1")
        );
        assert_eq!(of("spotify_crack"), ["Cynosphere", "Nuckyz"]);
        assert_eq!(plugins("Cynosphere").iter().map(|p| p.id).collect::<Vec<_>>(), ["no_f1", "spotify_crack", "no_track"]);
        assert_eq!(plugins(TANISH).iter().map(|p| p.id).collect::<Vec<_>>(), ["override_forum_defaults", "unsuppress_embeds"]);
        assert!(!vencord(TANISH) && vencord("Inbestigator"));
    }
}
