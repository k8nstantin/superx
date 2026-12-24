//! Opening a connection: where to, as whom, and the socket itself.

use surrealdb::engine::any::{connect, Any};
use surrealdb::opt::auth::Database;
use surrealdb::Surreal;

use crate::error::{Answer, Failure};

/// The one account the kernel signs in as (SUPERX_SCHEMA.md, section 2).
const ACCOUNT: &str = "superx_kernel";

/// How many calls the client holds for its socket. One: a call given up on
/// would otherwise wait there and still be sent when the server is back.
const QUEUE: usize = 1; // skill-allow: §9-const — not a setting: with more, a write given up on is still sent later (specs/kernel/624_superx_jeffe.xml, e5)

/// The password of the kernel's account. It cannot be printed:
///
/// ```compile_fail
/// println!("{:?}", superx_jeffe::Password::new("secret".to_string()));
/// ```
#[derive(Clone)]
pub struct Password(String);

impl Password {
    /// Takes the password as the operator's credentials file holds it.
    #[must_use]
    pub fn new(password: String) -> Self {
        Self(password)
    }
}

/// Where an instance's database is.
#[derive(Clone)]
pub struct Place {
    /// The address of the server, `ws://host:port`.
    pub endpoint: String,
    /// The namespace of the instance.
    pub namespace: String,
    /// The kernel's database in it.
    pub database: String,
    /// The password of the kernel's account.
    pub password: Password,
}

/// Opens a socket, chooses the database and signs in: three round trips. No
/// time limit of its own: the caller puts one on it.
pub(crate) async fn open(place: &Place) -> Answer<Surreal<Any>> {
    let db = connect(place.endpoint.as_str())
        .with_capacity(QUEUE)
        .await
        .map_err(unreachable)?;
    db.use_ns(place.namespace.as_str())
        .use_db(place.database.as_str())
        .await
        .map_err(unreachable)?;
    db.signin(Database {
        namespace: place.namespace.clone(),
        database: place.database.clone(),
        username: ACCOUNT.to_string(),
        password: place.password.0.clone(),
    })
    .await
    .map_err(unreachable)?;
    Ok(db)
}

/// Why there is no connection: nobody there, or a refusal by who is.
fn unreachable(error: surrealdb::Error) -> Failure {
    if error.is_connection() {
        Failure::NoConnection(Box::new(error))
    } else {
        Failure::Refused(Box::new(error))
    }
}
