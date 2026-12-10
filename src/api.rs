use axum::{Router, Json, extract::{State, DefaultBodyLimit}, http::{StatusCode, HeaderMap}, routing::{get,post}, response::{IntoResponse,Response}};
use serde::{Deserialize,Serialize};
use std::{sync::Arc, collections::{BTreeMap,HashSet},time::Duration};
use subtle::ConstantTimeEq;
use crate::providers::{models::{Release,MediaType},moviebox::client::MovieBoxClient};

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
    match tokio::time::timeout(Duration::from_secs(28),h5_search(&state.client,req.query.trim())).await {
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
    let result=tokio::time::timeout(Duration::from_secs(38),h5_streams(&state.client,&req.subject_id,req.season.unwrap_or(0),req.episode.unwrap_or(0),&req.kind)).await;
    match result {
        Ok(Ok(streams))=>{( [("cache-control","no-store")],Json(serde_json::json!({"success":true,"count":streams.len(),"streams":streams}))).into_response()},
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


// Web API path: no mobile signing, forged IP headers or video proxy.
const H5: &str = "https://h5-api.aoneroom.com/wefeed-h5api-bff";
const WEB_UA: &str = "Mozilla/5.0";
async fn h5_session(client:&MovieBoxClient)->Result<reqwest::header::HeaderMap,String> {
    use reqwest::header::{HeaderMap,HeaderValue};
    let mut headers=HeaderMap::new();
    for (key,value) in [("user-agent",WEB_UA),("referer","https://moviebox.ph/"),("origin","https://moviebox.ph"),("x-client-info",r#"{"timezone":"Asia/Kolkata"}"#)] {
        headers.insert(reqwest::header::HeaderName::from_bytes(key.as_bytes()).unwrap(),HeaderValue::from_static(value));
    }
    let response=client.http_client().get(format!("{H5}/home?host=moviebox.ph")).headers(headers.clone()).send().await.map_err(|_|"Web session network error")?;
    if !response.status().is_success(){return Err(format!("Web session HTTP {}",response.status().as_u16()))}
    let token=response.headers().get("x-user").and_then(|x|x.to_str().ok()).and_then(|x|serde_json::from_str::<serde_json::Value>(x).ok()).and_then(|v|v.get("token").and_then(|t|t.as_str()).map(str::to_owned)).ok_or("Web guest token missing")?;
    headers.insert("authorization",HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_|"Invalid web token")?);
    headers.insert("cookie",HeaderValue::from_str(&format!("token={token}")).map_err(|_|"Invalid web cookie")?);
    Ok(headers)
}
async fn h5_data(response:reqwest::Response)->Result<serde_json::Value,String>{
    if !response.status().is_success(){return Err(format!("Web API HTTP {}",response.status().as_u16()))}
    if response.content_length().unwrap_or(0)>2_000_000{return Err("Web response too large".into())}
    let bytes=response.bytes().await.map_err(|_|"Web response read failed")?;
    if bytes.len()>2_000_000{return Err("Web response too large".into())}
    let value:serde_json::Value=serde_json::from_slice(&bytes).map_err(|_|"Invalid web response JSON")?;
    if value.get("code").and_then(|c|c.as_i64())!=Some(0){return Err("Web API rejected request".into())}
    value.get("data").cloned().ok_or("Web API data missing".into())
}
async fn h5_search(client:&MovieBoxClient,query:&str)->Result<Vec<crate::providers::models::CatalogItem>,String>{
    let headers=h5_session(client).await?;
    let response=client.http_client().post(format!("{H5}/subject/search")).headers(headers).json(&serde_json::json!({"keyword":query,"page":1,"perPage":24})).send().await.map_err(|_|"Web search network error")?;
    let data=h5_data(response).await?;
    Ok(data.get("items").and_then(|x|x.as_array()).into_iter().flatten().filter_map(crate::providers::moviebox::adapt::moviebox_subject_json_to_catalog_item).collect())
}
async fn h5_streams(client:&MovieBoxClient,id:&str,season:usize,episode:usize,kind:&str)->Result<Vec<Stream>,String>{
    let mut headers=h5_session(client).await?;
    let details=client.http_client().get(format!("{H5}/detail")).query(&[("subjectId",id)]).headers(headers.clone()).send().await.map_err(|_|"Web details network error")?;
    let data=h5_data(details).await?;
    let subject=&data["subject"];
    let actual_id=subject["subjectId"].as_str().ok_or("Web details missing subject")?;
    if actual_id!=id{return Err("Web details subject mismatch".into())}
    let expected_type=if kind=="series"{2}else{1};
    if subject["subjectType"].as_i64()!=Some(expected_type){return Err("Web details media type mismatch".into())}
    let slug=subject["detailPath"].as_str().ok_or("Web detail path missing")?;
    let mut referer=url::Url::parse("https://moviebox.ph/spa/videoPlayPage/movies/").unwrap();
    referer.path_segments_mut().map_err(|_|"Invalid player origin")?.pop_if_empty().push(slug);
    referer.query_pairs_mut().append_pair("id",id).append_pair("type",if kind=="series"{"/tv/detail"}else{"/movie/detail"}).append_pair("detailSe",&season.to_string()).append_pair("detailEp",&episode.to_string()).append_pair("lang","en");
    headers.insert("referer",reqwest::header::HeaderValue::from_str(referer.as_str()).map_err(|_|"Invalid player referer")?);
    let response=client.http_client().get(format!("{H5}/subject/play")).query(&[("subjectId",id.to_owned()),("se",season.to_string()),("ep",episode.to_string()),("detailPath",slug.to_owned())]).headers(headers).send().await.map_err(|_|"Web play network error")?;
    let data=h5_data(response).await?;
    let mut out=Vec::new();let mut seen=HashSet::new();
    for item in data["streams"].as_array().into_iter().flatten(){
        if item["vipLocked"].as_bool()==Some(true){continue}
        let Some(raw)=item["url"].as_str() else{continue};
        let Ok(url)=url::Url::parse(raw) else{continue};
        if url.scheme()!="https" || url.host_str().is_none() || !url.username().is_empty() || url.password().is_some() || crate::providers::moviebox::adapt::is_deprecation_notice_url(raw) || !seen.insert(raw.to_owned()){continue}
        let height=item["resolutions"].as_u64().or_else(||item["resolutions"].as_str().and_then(|s|s.parse().ok())).unwrap_or(0);
        let quality=if height>0{format!("{height}p")}else{"Auto".into()};
        out.push(Stream{label:format!("MovieBox · {quality}"),url:raw.into(),quality,provider:"MovieBox",headers:BTreeMap::from([("User-Agent".into(),WEB_UA.into()),("Referer".into(),referer.to_string())])});
        if out.len()>=40{break}
    }
    out.sort_by_key(|x|std::cmp::Reverse(x.quality.trim_end_matches('p').parse::<u64>().unwrap_or(0)));
    Ok(out)
}

#[cfg(test)]
mod live_h5_tests {
    use super::*;
    #[tokio::test]
    #[ignore = "Live third-party availability check; run explicitly"]
    async fn public_domain_movie_search_and_links() {
        let client=MovieBoxClient::new();
        let items=h5_search(&client,"Night of the Living Dead").await.unwrap();
        let item=items.iter().find(|i|i.title=="Night of the Living Dead" && i.year.as_deref()==Some("1968")).expect("Exact 1968 catalog match");
        let streams=h5_streams(&client,&item.id.value,0,0,"movie").await.unwrap();
        assert!(!streams.is_empty(),"No stream links returned");
        println!("Live web API: exact 1968 match; {} HTTPS stream links",streams.len());
        let first=&streams[0];
        let mut request=client.http_client().get(&first.url).header("Range","bytes=0-31");
        for (k,v) in &first.headers{request=request.header(k,v);}
        let mut response=request.send().await.unwrap();
        assert!(response.status().is_success(),"CDN refused range request: {}",response.status());
        let bytes=response.chunk().await.unwrap().expect("Empty CDN response");
        assert!(bytes.len()>=12 && &bytes[4..8]==b"ftyp","Not an MP4 header");
        println!("CDN range probe: HTTP {}; MP4 ftyp header confirmed",response.status());
    }
}
