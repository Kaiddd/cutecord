//! Badges on the profiles of the people behind cutecord and Vencord, like Vencord's BadgeAPI.
use serde_json::{json, Value};

struct Badge {
    id: &'static str,
    name: &'static str,
    emoji: &'static str,
    link: &'static str,
}
const OWNER: Badge = Badge { id: "cutecord_owner", name: "cutecord Owner", emoji: "1026533090627174460", link: "https://github.com/Kaiddd/cutecord" };
const CONTRIBUTOR: Badge = Badge {
    id: "cutecord_contributor",
    name: "cutecord Contributor",
    emoji: "1026533070955872337",
    link: "https://github.com/Kaiddd/cutecord/graphs/contributors",
};
const VENCORD_OWNER: Badge = Badge { id: "vencord_owner", name: "Vencord Owner", emoji: "1562267648857997356", link: "https://github.com/Vendicated/Vencord" };

/// Contributed? Add your Discord user id here.
const PEOPLE: &[(&str, &[Badge])] = &[
    // Kaiddd
    ("1492642701320126504", &[OWNER, CONTRIBUTOR]),
    // BSTaipan
    ("439355779401646081", &[CONTRIBUTOR]),
    // Ven
    ("343383572805058560", &[VENCORD_OWNER]),
];

/// `GET /users/{id}/profile`: puts them before Discord's own.
pub fn profile(v: &mut Value, id: &str) {
    let Some((_, mine)) = PEOPLE.iter().find(|p| p.0 == id) else { return };
    let Some(all) = v.get_mut("badges").and_then(Value::as_array_mut) else { return };
    // Discord makes `<cdn>/badge-icons/<icon>.png` of the icon.
    all.splice(0..0, mine.iter().map(|b| json!({ "id": b.id, "description": b.name, "icon": format!("../emojis/{}", b.emoji), "link": b.link })));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn badges_come_first_and_only_for_the_listed() {
        let own = json!({ "badges": [{ "id": "staff" }] });
        let (mut a, mut b) = (own.clone(), own.clone());
        profile(&mut a, "343383572805058560");
        profile(&mut b, "2");
        assert_eq!((a["badges"][0]["description"].as_str(), a["badges"][1]["id"].as_str()), (Some("Vencord Owner"), Some("staff")));
        assert_eq!(b, own);
        let mut c = own.clone();
        profile(&mut c, "1492642701320126504");
        assert_eq!(
            c["badges"].as_array().unwrap().iter().map(|b| b["id"].as_str().unwrap()).collect::<Vec<_>>(),
            ["cutecord_owner", "cutecord_contributor", "staff"]
        );
        let mut d = own.clone();
        profile(&mut d, "439355779401646081");
        assert_eq!((d["badges"][0]["id"].as_str(), d["badges"][1]["id"].as_str()), (Some("cutecord_contributor"), Some("staff")));
    }
}
