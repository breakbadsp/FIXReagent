use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Version {
    #[serde(rename = "FIX.4.2")]
    Fix42,
    #[serde(rename = "FIX.4.3")]
    Fix43,
    #[serde(rename = "FIX.4.4")]
    Fix44,
}

impl Version {
    pub const ALL: [Self; 3] = [Self::Fix42, Self::Fix43, Self::Fix44];
    pub fn begin_string(self) -> &'static str {
        match self {
            Self::Fix42 => "FIX.4.2",
            Self::Fix43 => "FIX.4.3",
            Self::Fix44 => "FIX.4.4",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Definition {
    pub name: String,
    pub kind: String,
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Member {
    Field(u32, bool),
    Group(u32, bool, Vec<Member>),
    Component(String, bool),
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub name: String,
    pub members: Vec<Member>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dictionary {
    pub fields: BTreeMap<u32, Definition>,
    pub messages: BTreeMap<String, Message>,
    pub header: Vec<Member>,
    pub trailer: Vec<Member>,
    pub components: BTreeMap<String, Vec<Member>>,
    pub lengths: BTreeMap<u32, u32>,
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub(crate) version: Version,
    pub(crate) dictionary: Arc<Dictionary>,
    pub(crate) digest: String,
    pub(crate) venue: bool,
}

impl Profile {
    pub fn standard(version: Version) -> Self {
        static BUILTINS: LazyLock<[Profile; 3]> = LazyLock::new(|| {
            let sources = [
                include_str!("../data/FIX.4.2.json"),
                include_str!("../data/FIX.4.3.json"),
                include_str!("../data/FIX.4.4.json"),
            ];
            Version::ALL.map(|version| {
                let dictionary =
                    serde_json::from_str(sources[version as usize]).expect("checked-in dictionary");
                Profile::new(version, dictionary, false)
            })
        });
        BUILTINS[version as usize].clone()
    }

    pub(crate) fn new(version: Version, dictionary: Dictionary, venue: bool) -> Self {
        let bytes =
            serde_json::to_vec(&(version, &dictionary, venue)).expect("serializable dictionary");
        Self {
            version,
            dictionary: Arc::new(dictionary),
            venue,
            digest: format!("{:x}", Sha256::digest(bytes)),
        }
    }

    pub fn version(&self) -> Version {
        self.version
    }
    pub fn dictionary(&self) -> &Dictionary {
        &self.dictionary
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
    pub fn is_venue(&self) -> bool {
        self.venue
    }
    pub fn field(&self, tag: u32) -> Option<&Definition> {
        self.dictionary.fields.get(&tag)
    }
}
