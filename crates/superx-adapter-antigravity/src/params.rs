//! What the adapter is tuned by. Every tunable is a parameter on its
//! registry entity, set with `superx param set adapter_antigravity <name>
//! <json>`, and runs on the fallback below until it is set (§9). The
//! fallbacks are written here and nowhere else. A value of the wrong shape
//! is refused by name and its fallback stands in for it: the adapter never
//! runs on a guess, and never hides one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use superx_kernel::types::Value;
use superx_kernel::{Kernel, KernelError, NodeKind};

use crate::line::Roles;
use crate::transcript::Pattern;
use crate::ADAPTER_NAME;

/// Where Antigravity keeps its files. A leading `~` is the home folder of
/// the user the adapter runs as.
pub const ROOT_PARAM: &str = "attr_antigravity_root";
const FALLBACK_ROOT: &str = "~/.gemini/antigravity-cli"; // skill-allow: §9-default — agent-format default; the operator overrides via attr_antigravity_root

/// The transcript of a conversation, under the root; its `*` is the
/// conversation id.
pub const TRANSCRIPT_PARAM: &str = "attr_antigravity_transcript";
/// What comes before and after the `*`: `brain/*/.system_generated/logs/transcript_full.jsonl`.
const FALLBACK_TRANSCRIPT: (&str, &str) = ("brain", ".system_generated/logs/transcript_full.jsonl"); // skill-allow: §9-default — agent-format default; the operator overrides via attr_antigravity_transcript

/// The role each line type is captured under; `*` is every other type.
pub const ROLES_PARAM: &str = "attr_antigravity_roles";
const FALLBACK_ROLES: [(&str, &str); 3] = [("USER_INPUT", "user"), ("PLANNER_RESPONSE", "assistant"), ("GENERIC", "tool")];
/// The fallback's role for every other type, its `*`.
const FALLBACK_OTHER_ROLE: &str = "system";

/// Seconds between passes; 0 pauses it.
pub const POLL_SECS_PARAM: &str = "attr_antigravity_poll_secs";
const FALLBACK_POLL_SECS: u64 = 5; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_poll_secs

/// The most read from one transcript in one read, in bytes.
pub const PASS_BYTES_PARAM: &str = "attr_antigravity_pass_bytes";
const FALLBACK_PASS_BYTES: u64 = 8_388_608; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_pass_bytes

/// The time limit of one kernel call or one file read, in seconds.
pub const CALL_SECS_PARAM: &str = "attr_antigravity_call_secs";
const FALLBACK_CALL_SECS: u64 = 120; // skill-allow: §9-const — bootstrap fallback, overridable by attr_antigravity_call_secs

/// Every parameter's name, in the order status lists them.
pub const NAMES: [&str; 6] = [ROOT_PARAM, TRANSCRIPT_PARAM, ROLES_PARAM, POLL_SECS_PARAM, PASS_BYTES_PARAM, CALL_SECS_PARAM];

/// The parameters in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Params {
    /// The root, its `~` resolved.
    pub root: PathBuf,
    pub transcript: Pattern,
    pub roles: Roles,
    pub poll_secs: u64,
    pub pass_bytes: u64,
    pub call_secs: u64,
}

/// One parameter as it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub name: &'static str,
    /// The value in force, as it would be set.
    pub value: serde_json::Value,
    /// Whether a value is set (a refused one included).
    pub set: bool,
    /// Whether the value set was of the wrong shape, and the fallback runs.
    pub refused: bool,
    /// The shape a value must take.
    pub wanted: &'static str,
}

/// The parameters in force and how each one stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub params: Params,
    pub settings: Vec<Setting>,
}

impl Resolved {
    /// The parameters set to a value of the wrong shape.
    pub fn refused(&self) -> impl Iterator<Item = &Setting> {
        self.settings.iter().filter(|s| s.refused)
    }
}

/// The parameters as they stand on the adapter's registry entity. Before
/// the adapter is registered, every parameter is its fallback. Reads only.
///
/// # Errors
///
/// [`KernelError`] when the substrate cannot answer, or a parameter's row
/// is corrupt.
pub async fn resolve(kernel: &Kernel) -> Result<Resolved, KernelError> {
    let entity = match kernel.find_module_by_name(NodeKind::Adapter, ADAPTER_NAME).await {
        Ok(entity) => entity,
        // An instance defines no module type before its first boot.
        Err(KernelError::NotFound(_)) => None,
        Err(e) => return Err(e),
    };
    let mut values = BTreeMap::new();
    if let Some(entity) = entity {
        for name in NAMES {
            if let Some(v) = kernel.get_parameter(entity.clone(), name).await? {
                values.insert(name, v);
            }
        }
    }
    Ok(from_values(&values, home().as_deref()))
}

/// The home folder of the user the adapter runs as.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// The parameters from the values set, by name, with `home` standing for a
/// leading `~`; an unset value is its fallback, and so is one of the wrong
/// shape, which is refused.
#[must_use]
pub fn from_values(values: &BTreeMap<&'static str, Value>, home: Option<&Path>) -> Resolved {
    let mut r = Resolver { values, settings: Vec::new() };
    let root = r.read(
        ROOT_PARAM,
        "a non-empty string",
        FALLBACK_ROOT.to_string(),
        |v| match v {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        },
        |s| serde_json::Value::String(s.clone()),
    );
    let transcript = r.read(
        TRANSCRIPT_PARAM,
        "a relative path with exactly one *, which is a whole folder name",
        fallback_pattern(),
        |v| match v {
            Value::String(s) => Pattern::parse(s),
            _ => None,
        },
        |p| serde_json::Value::String(p.as_str().to_string()),
    );
    let roles = r.read(
        ROLES_PARAM,
        "an object of non-empty strings that holds the key *",
        fallback_roles(),
        |v| match v {
            Value::Object(o) => o
                .iter()
                .map(|(t, r)| match r {
                    Value::String(s) => Some((t.clone(), s.clone())),
                    _ => None,
                })
                .collect::<Option<BTreeMap<_, _>>>()
                .and_then(Roles::new),
            _ => None,
        },
        |roles| serde_json::Value::Object(roles.entries().into_iter().map(|(t, r)| (t.to_string(), r.into())).collect()),
    );
    let poll_secs = r.count(POLL_SECS_PARAM, 0, FALLBACK_POLL_SECS);
    let pass_bytes = r.count(PASS_BYTES_PARAM, 1, FALLBACK_PASS_BYTES);
    let call_secs = r.count(CALL_SECS_PARAM, 1, FALLBACK_CALL_SECS);
    let params = Params { root: expand(&root, home), transcript, roles, poll_secs, pass_bytes, call_secs };
    Resolved { params, settings: r.settings }
}

/// Every parameter its fallback.
#[must_use]
pub fn fallback(home: Option<&Path>) -> Resolved {
    from_values(&BTreeMap::new(), home)
}

fn fallback_pattern() -> Pattern {
    Pattern::around(FALLBACK_TRANSCRIPT.0, FALLBACK_TRANSCRIPT.1)
}

fn fallback_roles() -> Roles {
    Roles::fixed(&FALLBACK_ROLES, FALLBACK_OTHER_ROLE)
}

/// `path` with a leading `~` standing for `home`; as given when there is no
/// home to stand for it.
fn expand(path: &str, home: Option<&Path>) -> PathBuf {
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(path),
    }
}

/// Reads typed values out of the set parameters, noting how each stands.
struct Resolver<'a> {
    values: &'a BTreeMap<&'static str, Value>,
    settings: Vec<Setting>,
}

impl Resolver<'_> {
    fn read<T>(
        &mut self,
        name: &'static str,
        wanted: &'static str,
        fallback: T,
        parse: impl Fn(&Value) -> Option<T>,
        show: impl Fn(&T) -> serde_json::Value,
    ) -> T {
        let set = self.values.get(name);
        let parsed = set.and_then(&parse);
        let refused = set.is_some() && parsed.is_none();
        let value = parsed.unwrap_or(fallback);
        self.settings.push(Setting { name, value: show(&value), set: set.is_some(), refused, wanted });
        value
    }

    /// A whole number, `min` or more.
    fn count(&mut self, name: &'static str, min: u64, fallback: u64) -> u64 {
        let wanted = if min == 0 { "a whole number, 0 or more" } else { "a whole number, 1 or more" };
        self.read(
            name,
            wanted,
            fallback,
            |v| match v {
                Value::Number(n) => n.to_int().and_then(|i| u64::try_from(i).ok()).filter(|&i| i >= min),
                _ => None,
            },
            |&n| serde_json::Value::from(n),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(i: i64) -> Value {
        Value::Number(superx_kernel::types::Number::Int(i))
    }

    fn text(s: &str) -> Value {
        Value::String(s.to_string())
    }

    #[test]
    fn the_fallbacks_are_the_ones_the_spec_names() {
        let r = fallback(Some(Path::new("/home/u")));
        let p = &r.params;
        assert_eq!(p.root, PathBuf::from("/home/u/.gemini/antigravity-cli"));
        assert_eq!(Some(&p.transcript), Pattern::parse("brain/*/.system_generated/logs/transcript_full.jsonl").as_ref());
        assert_eq!(p.transcript.as_str(), "brain/*/.system_generated/logs/transcript_full.jsonl");
        let roles: Vec<(&str, &str)> = p.roles.entries().into_iter().collect();
        assert_eq!(roles, [("*", "system"), ("GENERIC", "tool"), ("PLANNER_RESPONSE", "assistant"), ("USER_INPUT", "user")]);
        assert_eq!((p.poll_secs, p.pass_bytes, p.call_secs), (5, 8_388_608, 120));
        assert_eq!(r.settings.iter().map(|s| s.name).collect::<Vec<_>>(), NAMES);
        assert!(r.settings.iter().all(|s| !s.set && !s.refused));
        assert_eq!(r.settings[0].value, serde_json::json!("~/.gemini/antigravity-cli"), "the root as it would be set");
    }

    #[test]
    fn a_value_of_the_wrong_shape_is_refused_by_name_and_its_fallback_runs() {
        let wrong = BTreeMap::from([
            (ROOT_PARAM, text("")),
            (TRANSCRIPT_PARAM, text("brain/*/*/t.jsonl")),
            (ROLES_PARAM, text("USER_INPUT=user")),
            (POLL_SECS_PARAM, number(-1)),
            (PASS_BYTES_PARAM, number(0)),
            (CALL_SECS_PARAM, text("120")),
        ]);
        let r = from_values(&wrong, Some(Path::new("/h")));
        assert_eq!(r.refused().map(|s| s.name).collect::<Vec<_>>(), NAMES, "each one refused by name");
        assert_eq!(r.params, fallback(Some(Path::new("/h"))).params, "and each runs on its fallback");
        assert!(r.settings.iter().all(|s| s.set));
    }

    #[test]
    fn roles_without_the_star_are_refused_and_a_set_value_runs() {
        let mut roles = superx_kernel::types::Object::new();
        roles.insert("GENERIC".to_string(), text("assistant"));
        let no_star = BTreeMap::from([(ROLES_PARAM, Value::Object(roles.clone()))]);
        assert_eq!(from_values(&no_star, None).refused().count(), 1);
        roles.insert("*".to_string(), text("other"));
        let set = BTreeMap::from([
            (ROLES_PARAM, Value::Object(roles)),
            (ROOT_PARAM, text("/abs/root")),
            (TRANSCRIPT_PARAM, text("convs/*/t.jsonl")),
            (POLL_SECS_PARAM, number(0)),
        ]);
        let r = from_values(&set, Some(Path::new("/h")));
        assert_eq!(r.refused().count(), 0);
        assert_eq!(r.params.roles.role(Some("GENERIC")), "assistant");
        assert_eq!(r.params.roles.role(Some("USER_INPUT")), "other");
        assert_eq!(r.params.root, PathBuf::from("/abs/root"));
        assert_eq!(r.params.transcript.path(Path::new("/r"), "c"), PathBuf::from("/r/convs/c/t.jsonl"));
        assert_eq!(r.params.poll_secs, 0, "0 pauses it");
    }

    #[test]
    fn a_leading_tilde_is_the_home_folder_and_stays_as_given_without_one() {
        assert_eq!(expand("~", Some(Path::new("/h"))), PathBuf::from("/h"));
        assert_eq!(expand("~/a/b", Some(Path::new("/h"))), PathBuf::from("/h/a/b"));
        assert_eq!(expand("~other/a", Some(Path::new("/h"))), PathBuf::from("~other/a"));
        assert_eq!(expand("~/a", None), PathBuf::from("~/a"));
    }
}
