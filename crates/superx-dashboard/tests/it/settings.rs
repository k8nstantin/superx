//! `param`: a parameter shown, set and shown as set; and what is refused.

use superx_dashboard::settings::{self, Ask};

use crate::rig::Rig;

const DAYS: &str = "attr_dashboard_days";

fn get(name: &str) -> Ask {
    let name = name.to_string();
    Ask::Get { name }
}

fn set(name: &str, value: &str) -> Ask {
    let (name, value) = (name.to_string(), value.to_string());
    Ask::Set { name, value }
}

/// It is its fallback until it is set, and what was set after.
#[tokio::test]
async fn a_parameter_is_shown_then_set_then_shown_as_set() {
    let rig = Rig::new().await;
    let shown = settings::answer(&rig.kernel, &get(DAYS), None).await;
    let fallback = format!("{DAYS} = 3650 (not set: its fallback)\n");
    assert_eq!(shown.unwrap(), fallback);
    let ask = set(DAYS, "45");
    let given = settings::given(&ask).unwrap();
    let said = settings::answer(&rig.kernel, &ask, given).await.unwrap();
    assert_eq!(said, format!("{DAYS} = 45\n"));
    let shown = settings::answer(&rig.kernel, &get(DAYS), None).await;
    assert_eq!(shown.unwrap(), format!("{DAYS} = 45\n"));
}

/// A refused value that another program set is shown as what it is.
#[tokio::test]
async fn a_value_of_the_wrong_shape_in_the_database_is_shown_as_refused() {
    let rig = Rig::new().await;
    rig.set("days", serde_json::json!("many")).await;
    let shown = settings::answer(&rig.kernel, &get(DAYS), None).await;
    let shown = shown.unwrap();
    assert!(
        shown.contains("(refused: it runs on its fallback)"),
        "{shown}"
    );
}

/// A name there is none of, a value that is not JSON and one of the wrong
/// shape are each refused before a call is made.
#[test]
fn what_cannot_be_set_is_refused_by_name() {
    for (name, value, says) in [
        ("attr_nobody", "1", "no parameter is named attr_nobody"),
        (DAYS, "many", "is not JSON"),
        (DAYS, "\"45\"", "nothing was set; its fallback is 3650"),
        (DAYS, "0", "nothing was set"),
    ] {
        let refused = settings::given(&set(name, value)).unwrap_err();
        assert!(refused.to_string().contains(says), "{value}: {refused}");
    }
    assert!(settings::given(&get("attr_nobody")).is_err());
}
