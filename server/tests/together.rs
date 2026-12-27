//! Groups, space allowed, log, comments and notifications.
mod common;
use common::{Client, id};
use serde_json::{Value, json};

async fn json_of(c: &Client, url: &str) -> Value {
    serde_json::from_slice(&c.get(url).await.2).unwrap()
}
async fn send(c: &Client, method: &str, url: &str, v: Value) -> u16 {
    c.send(method, url, &[("content-type", "application/json")], v.to_string()).await.0.as_u16()
}
async fn kinds(c: &Client, url: &str) -> Vec<String> {
    json_of(c, url).await["events"].as_array().unwrap().iter().map(|e| e["kind"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
async fn a_group_sees_what_is_shared_with_it() {
    let c = Client::new().await;
    let (max, zoe) = (c.guest("Max").await, c.guest("Zoé").await);
    assert_eq!(send(&max, "POST", "/api/groups", json!({"name": "Family", "members": []})).await, 403);
    let g: Value = serde_json::from_slice(&c.post("/api/groups", json!({"name": "Family", "members": [c.me().await, max.me().await, "unknown"]})).await.2).unwrap();
    assert_eq!(json_of(&max, "/api/groups").await[0]["members"].as_array().unwrap().len(), 2);
    assert_eq!(send(&c, "POST", "/api/groups", json!({"name": "family", "members": []})).await, 409);

    let d = c.folder("Holidays", None).await;
    let f = c.put("a.txt", Some(id(&d)), b"a").await;
    let url = format!("/api/items/{}/groups/{}", id(&d), id(&g));
    assert_eq!(send(&max, "PUT", &url, json!({"edit": true})).await, 404);
    assert_eq!(send(&c, "PUT", &url, json!({"edit": false})).await, 204);
    assert_eq!((max.sees(&f).await.unwrap()["role"].as_str(), zoe.sees(&f).await.is_none()), (Some("read"), true));
    let mine = c.sees(&d).await.unwrap();
    assert_eq!((mine["role"].as_str(), mine["shared"].as_bool(), c.all().await.len()), (Some("owner"), Some(true), 2), "Lou is in the group, and does not see the folder twice");
    // The widest permission wins.
    c.share(&d, &max, true).await;
    assert_eq!(max.sees(&f).await.unwrap()["role"], "edit");
    assert_eq!(send(&max, "DELETE", &format!("/api/items/{}/sharing/me", id(&d)), json!({})).await, 204);
    assert_eq!(max.sees(&f).await.unwrap()["role"], "read");
    assert_eq!(send(&max, "DELETE", &format!("/api/items/{}/sharing/me", id(&d)), json!({})).await, 409, "this is not how one leaves a group");
    assert_eq!(json_of(&c, &format!("/api/items/{}/sharing", id(&d))).await["groups"][0]["name"], "Family");
    assert_eq!(json_of(&c, "/api/sharing").await["people"][0]["name"], "Family");
    // Joining or leaving the group changes at once what one sees.
    let change = format!("/api/groups/{}", id(&g));
    assert_eq!(send(&c, "PUT", &change, json!({"name": "Family", "members": [zoe.me().await]})).await, 204);
    assert!(max.sees(&f).await.is_none() && zoe.sees(&f).await.is_some());
    assert_eq!(send(&max, "DELETE", &change, json!({})).await, 403);
    assert_eq!(send(&c, "DELETE", &change, json!({})).await, 204);
    assert!(zoe.sees(&f).await.is_none());
}

#[tokio::test]
async fn a_full_account_stops_there() {
    let c = Client::new().await;
    let max = c.guest("Max").await;
    let url = format!("/api/users/{}/quota", max.me().await);
    assert_eq!(send(&max, "PUT", &url, json!({"quota": 1000})).await, 403);
    assert_eq!(send(&c, "PUT", &url, json!({"quota": -1})).await, 400);
    assert_eq!(send(&c, "PUT", &url, json!({"quota": 10})).await, 204);
    assert_eq!(json_of(&max, "/api/items").await["quota"], 10);
    let f = max.put("a.txt", None, b"123456").await;
    let put = async |who: &Client, q: String, body: &'static str| who.send("PUT", &format!("/api/files?{q}"), &[], body).await.0.as_u16();
    assert_eq!(put(&max, "name=b".into(), "12345").await, 507);
    assert_eq!(put(&max, format!("name=a&replace={}", id(&f)), "12345").await, 507, "previous versions count");
    assert_eq!(max.act(json!({"action": "trash", "ids": [id(&f)]})).await.0, 200);
    assert_eq!(put(&max, "name=b".into(), "12345").await, 507, "so does the trash");
    max.act(json!({"action": "restore", "ids": [id(&f)]})).await;
    assert_eq!(max.post("/api/copies", json!({"ids": [id(&f)], "parentId": null})).await.0, 507);
    assert_eq!(max.send("POST", "/api/uploads", &[("tus-resumable", "1.0.0"), ("upload-length", "5"), ("upload-metadata", "filename YQ==")], "").await.0, 507);
    // What is stored in someone's folder counts for that person.
    let d = max.folder("To fill", None).await;
    max.share(&d, &c, true).await;
    assert_eq!(put(&c, format!("name=c&parentId={}", id(&d)), "12345").await, 507);
    assert_eq!(put(&c, format!("name=c&parentId={}", id(&d)), "1234").await, 200);
    assert_eq!(c.on_disk(), 2, "nothing is left after a refusal");
    assert_eq!(send(&c, "PUT", &url, json!({"quota": null})).await, 204);
    assert_eq!(put(&max, "name=b".into(), "12345").await, 200);
}

#[tokio::test]
async fn the_log_tells_each_person_only_what_they_see() {
    let c = Client::new().await;
    let (max, zoe) = (c.guest("Max").await, c.guest("Zoé").await);
    let d = c.folder("Folder", None).await;
    let f = c.put("a.txt", Some(id(&d)), b"a").await;
    c.act(json!({"action": "rename", "id": id(&f), "name": "b.txt"})).await;
    c.share(&d, &max, true).await;
    c.share(&d, &max, false).await;
    c.put("secret.txt", None, b"s").await;
    assert_eq!(kinds(&c, "/api/activity").await, ["add", "share", "rename", "add", "add"]);
    let log = json_of(&max, "/api/activity").await;
    assert_eq!(log["events"].as_array().unwrap().len(), 3);
    assert!(!log.to_string().contains("secret") && !log.to_string().contains("a.txt"), "neither the rest nor the former names: {log}");
    assert_eq!(kinds(&zoe, "/api/activity").await.len(), 0);
    assert_eq!(kinds(&c, &format!("/api/activity?item={}", id(&f))).await, ["rename", "add"]);
    assert_eq!(zoe.get(&format!("/api/activity?item={}", id(&f))).await.0, 404);
    // Saving a file ten times does not fill up the log.
    c.share(&d, &max, true).await;
    for n in 0..4 {
        let body = ["1", "2", "3", "4"][n];
        max.send("PUT", &format!("/api/files?name=x&replace={}", id(&f)), &[], body).await;
    }
    assert_eq!(kinds(&c, &format!("/api/activity?item={}", id(&f))).await, ["change", "rename", "add"]);
    let e = &json_of(&c, "/api/activity").await["events"][0];
    assert_eq!((e["actor"].as_str(), e["me"].as_bool(), e["name"].as_str()), (Some("Max"), Some(false), Some("b.txt")));
}

#[tokio::test]
async fn comments_reach_the_right_people() {
    let c = Client::new().await;
    let (max, zoe) = (c.guest("Max").await, c.guest("Zoé").await);
    let f = c.put("a.txt", None, b"a").await;
    let url = format!("/api/items/{}/comments", id(&f));
    assert_eq!(max.post(&url, json!({"text": "hello!"})).await.0, 404);
    c.share(&f, &max, false).await;
    assert_eq!(json_of(&max, "/api/items").await["unread"], 1, "shared with Max");
    assert_eq!(max.post(&url, json!({"text": "  "})).await.0, 400);
    let mine: Value = serde_json::from_slice(&max.post(&url, json!({"text": "Nice! @Zoé, look"})).await.2).unwrap();
    let news = json_of(&c, "/api/notifications").await;
    assert_eq!((news[0]["kind"].as_str(), news[0]["actor"].as_str(), news[0]["detail"].as_str()), (Some("comment"), Some("Max"), Some("Nice! @Zoé, look")));
    assert_eq!(json_of(&zoe, "/api/notifications").await, json!([]), "mentioned, but with no access to the file");
    c.share(&f, &zoe, false).await;
    c.post(&url, json!({"text": "and you @zoé?"})).await;
    assert_eq!(json_of(&zoe, "/api/notifications").await.as_array().unwrap().len(), 2);
    assert_eq!(json_of(&max, "/api/items").await["unread"], 2, "Max had already replied");
    let last = json_of(&max, "/api/notifications").await[0]["id"].as_i64().unwrap();
    assert_eq!(max.post("/api/notifications/read", json!({"upto": last})).await.0, 204);
    assert_eq!(json_of(&max, "/api/items").await["unread"], 0);
    assert_eq!(c.sees(&f).await.unwrap()["comments"], 2);
    // Each person removes their own, and the owner all of them.
    let theirs = json_of(&c, &url).await[1]["id"].as_str().unwrap().to_owned();
    assert_eq!(max.send("DELETE", &format!("/api/comments/{theirs}"), &[], "").await.0, 403);
    assert_eq!(c.send("DELETE", &format!("/api/comments/{}", id(&mine)), &[], "").await.0, 204);
    // Once the share is removed, its notifications say nothing more about the file.
    let who = zoe.me().await;
    c.send("DELETE", &format!("/api/items/{}/sharing/{who}", id(&f)), &[], "").await;
    assert_eq!(json_of(&zoe, "/api/notifications").await, json!([]));
    assert_eq!((json_of(&zoe, "/api/items").await["unread"].as_i64(), zoe.get(&url).await.0.as_u16()), (Some(0), 404));
}
