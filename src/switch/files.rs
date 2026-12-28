//! Access to the files of a Trinity game, however it stores them.

use super::trpfs::Trpfs;
use anyhow::Result;
use std::sync::Arc;

pub trait Files: Sync {
    fn contains(&self, path: &str) -> bool;
    fn read(&self, path: &str) -> Result<Arc<Vec<u8>>>;
    /// Skeletons below a part such as hair or clothes, the body first
    fn body_of(&self, path: &str) -> Vec<String>;
}

/// Name of the folder below `area` that `path` lies in
fn folder_in<'a>(path: &'a str, area: &str) -> Option<&'a str> {
    path.strip_prefix(area)?.split('/').next()
}

/// The player's clothes hang on one skeleton, those of other people on the one
/// of their build, which the first letters of the names tell: "df_face0001".
pub fn body_of(path: &str) -> Option<String> {
    if path.starts_with("chara/model_pc/") {
        return Some("chara/model_pc_base/model/p0_base.trskl".into());
    }
    let part = path.strip_prefix("chara/model_cc_vr/").and_then(|p| folder_in(p, p.get(..p.find('/')? + 1)?))?;
    let build = match part.split('_').next()? {
        // Women share the skeleton of men, their clips change its shape.
        "df" => "dm",
        "ff" => "fm",
        "gf" => "gm",
        other => other,
    };
    Some(format!("chara/model_cc_base/{build}/{build}_base.trskl"))
}

impl Files for Trpfs {
    fn contains(&self, path: &str) -> bool {
        Trpfs::contains(self, path)
    }
    fn read(&self, path: &str) -> Result<Arc<Vec<u8>>> {
        Trpfs::read(self, path)
    }
    fn body_of(&self, path: &str) -> Vec<String> {
        body_of(path).into_iter().collect()
    }
}
