//! What is not in the captured lines, as each source said it last.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::adapters::Stands;
use crate::facts::Text;
use crate::git::MainLine;
use crate::hub::Hub;
use crate::known::Known;
use crate::product::Products;
use crate::standing::Standing;

/// Every source, and what it said last.
#[derive(Debug, Clone, Default)]
pub struct Outside {
    /// Which product a folder is.
    pub products: Products,
    /// The folders git gave no answer for, since when, and why.
    pub unanswered: BTreeMap<Text, Known<()>>,
    /// The main line of each repository, by the folder git keeps it in.
    pub lines: BTreeMap<PathBuf, Known<MainLine>>,
    /// What still stands of what landed on it, by the same folder.
    pub standings: BTreeMap<PathBuf, Known<Standing>>,
    /// Pull requests and issues of each repository on GitHub, by
    /// `owner/name`.
    pub hubs: BTreeMap<String, Known<Hub>>,
    /// How each adapter stands, by the agent it captures.
    pub adapters: BTreeMap<String, Known<Stands>>,
    /// Whether something listens at each port that was asked.
    pub ports: BTreeMap<u16, bool>,
}
