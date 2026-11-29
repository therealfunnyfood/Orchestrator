//! The v1 write routes: stop, act and chat (design §3.3–3.7).

use super::routes::Route;
use super::v1::{err, Ctx, R1};

pub async fn dispatch(r: &Route, _c: &Ctx<'_>) -> R1 {
    Err(err(404, "not_found", format!("{} {} isn't built yet", r.method, r.path)))
}
