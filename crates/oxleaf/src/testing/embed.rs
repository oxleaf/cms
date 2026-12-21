//! An isolated DNS resolver to use with Laravel's HTTP fake in video tests.

use std::{net::IpAddr, pin::Pin, sync::Arc};

type Answers = Pin<Box<dyn Future<Output = Vec<IpAddr>> + Send>>;
type Lookup = Arc<dyn Fn(&'static str) -> Answers + Send + Sync>;

tokio::task_local! {
    static DNS: Lookup;
}

/// Scope DNS answers to a test. Pair with the framework's HTTP fake for the actual requests.
/// Even an injected answer must pass all address checks.
pub async fn with_embed_dns<T, F>(
    lookup: impl Fn(&'static str) -> F + Send + Sync + 'static,
    test: impl Future<Output = T>,
) -> T
where
    F: Future<Output = Vec<IpAddr>> + Send + 'static,
{
    DNS.scope(Arc::new(move |host| Box::pin(lookup(host))), test)
        .await
}

pub(crate) async fn embed_addresses(host: &'static str) -> Option<Vec<IpAddr>> {
    let answer = DNS.try_with(|lookup| lookup(host)).ok()?;
    Some(answer.await)
}
