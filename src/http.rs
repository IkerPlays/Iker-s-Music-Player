//! Cliente HTTP compartido.

use std::sync::OnceLock;
use std::time::Duration;

pub const USER_AGENT: &str = concat!(
    "IkersMusic/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/IkerPlays/Iker-s-Music-Player)"
);

pub fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(8)))
                .user_agent(USER_AGENT)
                .build(),
        )
    })
}

/// GET que devuelve JSON, con parámetros ya escapados.
pub fn get_json<T: serde::de::DeserializeOwned>(
    url: &str,
    query: &[(&str, &str)],
    referer: Option<&str>,
) -> Result<T, ureq::Error> {
    let mut req = agent().get(url).config().timeout_global(Some(Duration::from_secs(12))).build();
    for (k, v) in query {
        req = req.query(k, v);
    }
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    req.call()?.body_mut().with_config().limit(4 * 1024 * 1024).read_json()
}
