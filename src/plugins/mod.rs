//! Plugins are transformations of Discord's own data. They match objects by shape ("has a username
//! and an id"), not by endpoint, so new endpoints and fields keep working without changes here.
pub mod access;
pub mod badges;
pub mod channels;
pub mod messages;
pub mod outgoing;
pub mod people;
pub mod small;
pub mod translate;

use crate::{
    settings::Settings,
    state::{Json, State},
};
use serde_json::Value;

/// Applies every shape-based plugin to a whole JSON tree. `guild` is the server it belongs to, if known.
pub fn rewrite(v: &mut Value, s: &Settings, st: &mut State, guild: Option<&str>) {
    match v {
        Value::Array(a) => a.iter_mut().for_each(|x| rewrite(x, s, st, guild)),
        Value::Object(_) => {
            let own = v.s("guild_id").map(str::to_string);
            let guild = own.as_deref().or(guild);
            if v.s("username").is_some() {
                if s.plugins.i_love_spam {
                    small::no_spammer(v)
                }
                st.note_user(v)
            }
            if messages::is_message(v) {
                messages::incoming(v, s, st);
                if s.plugins.unindent {
                    if let Some(n) = v.s("content").map(small::unindent_blocks).filter(|n| v.s("content") != Some(n)) {
                        v["content"] = n.into()
                    }
                }
            }
            if s.plugins.no_reply_mention || s.plugins.role_color_everywhere || s.plugins.view_icons || s.plugins.show_hidden_channels {
                outgoing::note_roles(v, guild, st)
            }
            people::names(v, s, st);
            people::seen(v, st);
            people::presence(v, st);
            if s.plugins.fake_nitro && v["available"] == false {
                outgoing::unlock(v, s)
            }
            if s.plugins.fix_images_quality {
                messages::picture(v, s)
            }
            if let Some(o) = v.as_object_mut() {
                for (_, x) in o.iter_mut() {
                    if x.is_object() || x.is_array() {
                        rewrite(x, s, st, guild)
                    }
                }
            }
        }
        _ => {}
    }
}
