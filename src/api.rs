use axum::{Router, Json, extract::{State, DefaultBodyLimit}, http::{StatusCode, HeaderMap}, routing::{get,post}, response::{IntoResponse,Response}};
use serde::{Deserialize,Serialize};
use std::{sync::Arc, collections::{BTreeMap,HashSet},time::Duration};
use subtle::ConstantTimeEq;
use crate::providers::{Provider,ReleaseProvider,models::{Release,MediaType},moviebox::client::MovieBoxClient};

#[derive(Clone)]
pub struct AppState { pub client: MovieBoxClient, pub key: String, pub slots: Arc<tokio::sync::Semaphore> }
pub fn router(state: AppState) -> Router {
    Router::new().route("/health",get(|| async { Json(serde_json::json!({"ok":true,"service":"moviebox-render-api"})) }))
        .route("/v1/search",post(search)).route("/v1/streams",post(streams))
        .layer(DefaultBodyLimit::max(8192)).with_state(state)
}
fn failure(status: StatusCode, message: &str)->Response {
    (status,[("cache-control","no-store")],Json(serde_json::json!({"success":false,"count":0,"streams":[],"error":message}))).into_response()
}
fn authorize(headers:&HeaderMap,state:&AppState)->bool {
    let expected=format!("Bearer {}",state.key);
    headers.get("authorization").map(|h| h.as_bytes().ct_eq(expected.as_bytes()).into()).unwrap_or(false)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchRequest { query:String, #[serde(rename="type")] kind:String }
async fn search(State(state):State<AppState>,headers:HeaderMap,Json(req):Json<SearchRequest>)->Response {
    if !authorize(&headers,&state) {return failure(StatusCode::UNAUTHORIZED,"Unauthorized")}
    if req.query.trim().is_empty() || req.query.len()>200 || !["movie","series"].contains(&req.kind.as_str()) {return failure(StatusCode::BAD_REQUEST,"Invalid search")}
    let Ok(_permit)=state.slots.clone().try_acquire_owned() else {return failure(StatusCode::TOO_MANY_REQUESTS,"Busy; retry later")};
    match tokio::time::timeout(Duration::from_secs(28),Provider::search(&state.client,req.query.trim(),1)).await {
        Ok(Ok(items))=> {
            let results:Vec<_>=items.into_iter().filter(|i| matches!((&i.media_type, req.kind.as_str()),(MediaType::Movie,"movie")|(MediaType::Series,"series"))).take(30).collect();
            ([("cache-control","no-store")],Json(serde_json::json!({"success":true,"results":results}))).into_response()
        },
        Ok(Err(_))=>failure(StatusCode::BAD_GATEWAY,"MovieBox search unavailable"),
        Err(_)=>failure(StatusCode::GATEWAY_TIMEOUT,"MovieBox search timed out")
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamsRequest { subject_id:String, #[serde(rename="type")] kind:String, season:Option<usize>,episode:Option<usize> }
fn valid_request(req:&StreamsRequest)->bool {
    !req.subject_id.is_empty() && req.subject_id.len()<=40 && req.subject_id.bytes().all(|c| c.is_ascii_digit()) &&
    match req.kind.as_str() {
        "movie"=> req.season.unwrap_or(0)==0 && req.episode.unwrap_or(0)==0,
        "series"=> matches!(req.season,Some(1..=1000)) && matches!(req.episode,Some(1..=100000)),
        _=>false
    }
}
#[derive(Serialize,Debug)]
pub struct Stream { pub label:String,pub url:String,pub quality:String,pub provider:&'static str,pub headers:BTreeMap<String,String> }
pub fn convert(releases:Vec<Release>)->Vec<Stream> {
    let mut ranked:Vec<_>=releases.into_iter().map(|r|(r.resolution_u64(),r)).collect();
    ranked.sort_by(|a,b|b.0.cmp(&a.0));
    let mut seen=HashSet::new();let mut streams=Vec::new();
    for (_,release) in ranked {
        for mirror in release.mirrors {
            let Ok(url)=url::Url::parse(&mirror.resolver_url) else {continue};
            if url.scheme()!="https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() {continue}
            // The upstream emits direct CDN URLs for MP4 and signed DASH manifests.
            // Never send unresolved web/embed pages to the native player.
            let path=url.path().to_ascii_lowercase();
            if !(mirror.direct_file || path.ends_with(".mp4") || path.ends_with(".mpd") || path.ends_with(".m3u8") || path.ends_with(".mkv")) {continue}
            if crate::providers::moviebox::adapt::is_deprecation_notice_url(&mirror.resolver_url) || !seen.insert(mirror.resolver_url.clone()) {continue}
            let headers=mirror.headers.into_iter().filter(|(k,v)| {
                ["user-agent","referer","origin","cookie","authorization","accept"].iter().any(|allowed|k.eq_ignore_ascii_case(allowed))
                    && !v.contains(['\r','\n']) && v.len()<=32768
            }).collect();
            let quality=release.quality.clone().unwrap_or_else(||"Auto".into());
            streams.push(Stream{label:format!("MovieBox · {}",release.filename),url:mirror.resolver_url,quality,provider:"MovieBox",headers});
            if streams.len()>=40 {return streams}
        }
    }
    streams
}
async fn streams(State(state):State<AppState>,headers:HeaderMap,Json(req):Json<StreamsRequest>)->Response {
    if !authorize(&headers,&state) {return failure(StatusCode::UNAUTHORIZED,"Unauthorized")}
    if !valid_request(&req) {return failure(StatusCode::BAD_REQUEST,"Invalid subject or episode")}
    let Ok(_permit)=state.slots.clone().try_acquire_owned() else {return failure(StatusCode::TOO_MANY_REQUESTS,"Busy; retry later")};
    let result=tokio::time::timeout(Duration::from_secs(38),state.client.episode_streams(&req.subject_id,req.season.unwrap_or(0),req.episode.unwrap_or(0))).await;
    match result {
        Ok(Ok(releases))=>{let streams=convert(releases);( [("cache-control","no-store")],Json(serde_json::json!({"success":true,"count":streams.len(),"streams":streams}))).into_response()},
        Ok(Err(_))=>failure(StatusCode::BAD_GATEWAY,"MovieBox streams unavailable"),
        Err(_)=>failure(StatusCode::GATEWAY_TIMEOUT,"MovieBox streams timed out")
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;
    #[tokio::test]
    async fn health_and_auth() {
        let app=router(AppState{client:MovieBoxClient::new(),key:"test-secret-long-enough".into(),slots:Arc::new(tokio::sync::Semaphore::new(2))});
        let response=app.clone().oneshot(axum::http::Request::builder().uri("/health").body(axum::body::Body::empty()).unwrap()).await.unwrap();
        assert_eq!(response.status(),StatusCode::OK);
        let response=app.oneshot(axum::http::Request::builder().method("POST").uri("/v1/streams").header("content-type","application/json").body(axum::body::Body::from(r#"{"subject_id":"123","type":"movie"}"#)).unwrap()).await.unwrap();
        assert_eq!(response.status(),StatusCode::UNAUTHORIZED);
    }
    #[test]
    fn rejects_invalid_episode_and_subject() {
        let good=StreamsRequest{subject_id:"123".into(),kind:"series".into(),season:Some(2),episode:Some(3)};
        assert!(valid_request(&good));
        assert!(!valid_request(&StreamsRequest{subject_id:"123&other=1".into(),..good}));
    }
}
