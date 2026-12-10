pub mod models;
pub mod moviebox;
use std::future::Future;
use models::{CatalogItem, MediaDetails, ProviderError, ProviderKind, Release};

pub struct ProviderCapabilities {
    pub supports_search: bool,
    pub supports_pagination: bool,
    pub supports_series: bool,
    pub supports_subtitles: bool,
    pub supports_homepage: bool,
}

pub trait Provider: Send + Sync {
    fn id(&self) -> ProviderKind;
    fn capabilities(&self) -> ProviderCapabilities;
    fn search(&self, query: &str, page: usize) -> impl Future<Output = Result<Vec<CatalogItem>, ProviderError>> + Send;
    fn details(&self, id: &str) -> impl Future<Output = Result<MediaDetails, ProviderError>> + Send;
}
pub trait ReleaseProvider: Provider {
    fn episode_streams(&self, id: &str, season: usize, episode: usize) -> impl Future<Output = Result<Vec<Release>, ProviderError>> + Send;
}
