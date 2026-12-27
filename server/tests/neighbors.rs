//! Two Attics talking to each other over the network.
mod common;
use common::{Client, id};
use serde_json::{Value, json};
use std::net::SocketAddr;

fn parse(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(b)))
}
async fn serve(c: &Client) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    let app = c.app.clone().into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    at
}
async fn link(c: &Client, item: &Value, password: Option<&str>) -> String {
    let r = c.post(&format!("/api/items/{}/links", id(item)), json!({"expires": attic::now() + 1_000_000, "password": password})).await;
    parse(&r.2)["token"].as_str().unwrap().into()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_from_another_attic() {
    let (far, near) = (Client::new().await, Client::new().await);
    let at = serve(&far).await;
    let d = far.folder("Holidays", None).await;
    let sub = far.folder("Café", Some(id(&d))).await;
    let f = far.put("a.html", Some(id(&sub)), b"<script>1</script>").await;
    let secret = far.put("secret", None, b"s").await;
    let token = link(&far, &d, Some("open up fast")).await;
    let url = format!("{at}/#/link/{token}");
    assert_eq!(near.post("/api/neighbors", json!({"link": url})).await.0, 428);
    assert_eq!(near.post("/api/neighbors", json!({"link": url, "password": "no no no"})).await.0, 403);
    let n = parse(&near.post("/api/neighbors", json!({"link": url, "password": "open up fast"})).await.2);
    assert_eq!(near.post("/api/neighbors", json!({"link": url, "password": "open up fast"})).await.0, 200);
    let all = parse(&near.get("/api/neighbors").await.2);
    assert_eq!((all.as_array().unwrap().len(), all[0]["name"].as_str(), all[0]["owner"].as_str()), (1, Some("Holidays"), Some("Lou")));

    let base = format!("/api/neighbors/{}", id(&n));
    assert_eq!(parse(&near.get(&base).await.2)["items"].as_array().unwrap().len(), 3);
    let (s, h, b) = near.send("GET", &format!("{base}/files/{}?name=a.html", id(&f)), &[("range", "bytes=0-6")], "").await;
    assert_eq!((s.as_u16(), b.as_slice()), (206, b"<script".as_slice()));
    assert!(h["content-type"] == "text/plain; charset=utf-8" && h["content-security-policy"].to_str().unwrap().contains("sandbox"), "a page from elsewhere does not run here");
    assert_eq!(near.get(&format!("{base}/files/{}", id(&secret))).await.0, 404);
    assert_eq!(near.get(&format!("{base}/files/..%2f..%2fx")).await.0, 404);
    let zip = near.send("POST", &format!("{base}/archive"), &[("content-type", "application/x-www-form-urlencoded")], format!("ids={}", id(&d))).await;
    assert_eq!((zip.0.as_u16(), &zip.2[..2]), (200, b"PK".as_slice()));

    let kept = near.post(&format!("{base}/keep"), json!({"id": id(&d), "parentId": null})).await;
    assert_eq!(kept.0, 200, "{}", String::from_utf8_lossy(&kept.2));
    let mine = near.all().await;
    let copy = mine.iter().find(|i| i["name"] == "a.html").unwrap();
    assert_eq!((mine.len(), copy["modified"].as_i64(), near.get(&format!("/api/files/{}", id(copy))).await.2), (3, Some(1_700_000_000_000), b"<script>1</script>".to_vec()));
    assert_eq!(attic::files::verify(&near.state.db(), &near.dir).unwrap().problems.len(), 0);

    // To each their own list, and home addresses stay with the person who manages it.
    let max = near.guest("Max").await;
    assert_eq!(max.get(&base).await.0, 404);
    assert_eq!(max.post("/api/neighbors", json!({"link": url})).await.0, 403);
    far.send("DELETE", &format!("/api/links/{token}"), &[], "").await;
    assert_eq!(near.get(&base).await.0, 404, "the link is removed there");
    assert_eq!(near.send("DELETE", &base, &[], "").await.0, 204);
    assert_eq!(parse(&near.get("/api/neighbors").await.2), json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn sending_to_someone_elsewhere() {
    let (from, to) = (Client::new().await, Client::new().await);
    let (here, there) = (serve(&from).await, serve(&to).await);
    let f = from.put("a.txt", None, b"a").await;
    let url = format!("/api/items/{}/send", id(&f));
    assert_eq!(from.post(&url, json!({"to": "Lou", "here": here})).await.0, 400);
    assert_eq!(from.post(&url, json!({"to": "Lou@http://127.0.0.1:1", "here": here})).await.0, 400);
    assert_eq!(from.sees(&f).await.unwrap()["shared"], false, "no link left behind after a failure");
    assert_eq!(from.post(&url, json!({"to": format!("Lou@{there}"), "here": here})).await.0, 200);
    assert_eq!(from.post(&url, json!({"to": format!("Inconnu@{there}"), "here": here})).await.0, 200, "nothing says whether this account exists");
    let news = parse(&to.get("/api/notifications").await.2);
    assert_eq!((news.as_array().unwrap().len(), news[0]["kind"].as_str(), news[0]["name"].as_str()), (1, Some("neighbor"), Some("a.txt")));
    assert_eq!(news[0]["detail"].as_str(), here.strip_prefix("http://"));
    let n = to.post("/api/neighbors", json!({"link": news[0]["link"]})).await;
    assert_eq!(n.0, 200);
    assert_eq!(to.send("DELETE", &format!("/api/notifications/{}", news[0]["id"]), &[], "").await.0, 204);
    assert_eq!(parse(&to.get("/api/notifications").await.2), json!([]));
    assert_eq!(to.with(String::new()).post("/api/neighbors/incoming", json!({"to": "Lou", "from": "x", "name": "y", "link": "javascript:alert(1)#/link/ff"})).await.0, 400);
}
