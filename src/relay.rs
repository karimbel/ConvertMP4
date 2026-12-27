//! X refuse souvent les visiteurs sans compte. Comme les convertisseurs en ligne, on demande alors
//! l'adresse directe de la vidéo à un relais public. Seul le numéro du post lui est envoyé.

use serde_json::{Value, json};

use crate::tools::Tools;

const RELAYS: [&str; 2] = [
    "https://api.fxtwitter.com/status/",
    "https://api.vxtwitter.com/Twitter/status/",
];

/// Numéro du post si le lien vient de X.
pub fn post_id(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let domain = ["www.", "mobile.", "m."]
        .iter()
        .find_map(|prefix| host.strip_prefix(prefix))
        .unwrap_or(&host);
    if !matches!(domain, "x.com" | "twitter.com") {
        return None;
    }
    let after = path
        .split_once("status/")
        .or_else(|| path.split_once("statuses/"))?
        .1;
    let end = after
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after.len());
    (end > 0).then(|| &after[..end])
}

/// Description des vidéos du post, au format attendu par `yt-dlp --load-info-json`.
pub fn video_info(id: &str, tools: &Tools) -> Option<Value> {
    RELAYS.iter().find_map(|relay| {
        let reply = tools.http_get(&format!("{relay}{id}"))?;
        parse(id, &serde_json::from_slice(&reply).ok()?)
    })
}

fn parse(id: &str, reply: &Value) -> Option<Value> {
    // fxtwitter range tout sous « tweet », vxtwitter à la racine.
    let (author, text, media) = match reply.get("tweet") {
        Some(tweet) => (
            &tweet["author"]["name"],
            &tweet["text"],
            &tweet["media"]["all"],
        ),
        None => (&reply["user_name"], &reply["text"], &reply["media_extended"]),
    };
    let title = format!(
        "{} - {}",
        author.as_str().unwrap_or("X"),
        text.as_str().unwrap_or_default()
    );
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");

    let videos: Vec<Vec<Value>> = media
        .as_array()?
        .iter()
        .filter(|m| matches!(m["type"].as_str(), Some("video" | "gif")))
        .map(formats)
        .filter(|formats| !formats.is_empty())
        .collect();
    let several = videos.len() > 1;
    let entries: Vec<Value> = videos
        .into_iter()
        .enumerate()
        .map(|(i, formats)| {
            let id = if several { format!("{id}-{}", i + 1) } else { id.to_string() };
            json!({ "id": id, "title": title, "ext": "mp4", "formats": formats })
        })
        .collect();
    (!entries.is_empty()).then(|| Value::Array(entries))
}

fn formats(media: &Value) -> Vec<Value> {
    let listed = media["formats"].as_array().into_iter().flatten();
    let mut formats: Vec<Value> = listed.filter_map(format).collect();
    if formats.is_empty() {
        formats.extend(format(media));
    }
    formats
}

fn format(source: &Value) -> Option<Value> {
    let url = source["url"].as_str()?;
    // Le relais ne doit pouvoir désigner que les serveurs vidéo de X.
    let path = url.strip_prefix("https://video.twimg.com/")?;
    if !path.split('?').next()?.ends_with(".mp4") {
        return None;
    }
    let size = path.split('/').find_map(|part| {
        let (w, h) = part.split_once('x')?;
        Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))
    });
    let bitrate = source["bitrate"].as_u64().unwrap_or(0) / 1000;
    Some(json!({
        "format_id": format!("mp4-{bitrate}"),
        "url": url,
        "ext": "mp4",
        "vcodec": "h264",
        "acodec": "aac",
        "tbr": bitrate,
        "width": size.map(|s| s.0),
        "height": size.map(|s| s.1),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_post_number() {
        assert_eq!(post_id("https://x.com/a/status/123?s=20"), Some("123"));
        assert_eq!(post_id("https://mobile.twitter.com/a/status/9/video/1"), Some("9"));
        assert_eq!(post_id("https://x.com/a"), None);
        assert_eq!(post_id("https://x.com/a/status/"), None);
        assert_eq!(post_id("https://netflix.com/a/status/123"), None);
    }

    #[test]
    fn reads_fxtwitter() {
        let reply = json!({"tweet": {
            "author": {"name": "Zoé"}, "text": "a\n b",
            "media": {"all": [
                {"type": "photo", "url": "https://pbs.twimg.com/a.jpg"},
                {"type": "video", "url": "https://video.twimg.com/v/576x1024/b.mp4", "formats": [
                    {"url": "https://video.twimg.com/v/pl/b.m3u8"},
                    {"url": "https://video.twimg.com/v/320x568/a.mp4?tag=29", "bitrate": 632000},
                    {"url": "https://video.twimg.com/v/576x1024/b.mp4?tag=29", "bitrate": 2176000}
                ]}
            ]}
        }});
        let info = parse("7", &reply).unwrap();
        assert_eq!(info.as_array().unwrap().len(), 1);
        assert_eq!(info[0]["id"], "7");
        assert_eq!(info[0]["title"], "Zoé - a b");
        assert_eq!(info[0]["formats"].as_array().unwrap().len(), 2);
        assert_eq!(info[0]["formats"][1]["height"], 1024);
    }

    #[test]
    fn reads_vxtwitter_with_several_videos() {
        let video = |name| json!({"type": "video", "url": format!("https://video.twimg.com/{name}.mp4")});
        let reply = json!({"user_name": "Z", "text": "t", "media_extended": [video("a"), video("b")]});
        let info = parse("7", &reply).unwrap();
        assert_eq!(info[0]["id"], "7-1");
        assert_eq!(info[1]["id"], "7-2");
    }

    #[test]
    fn refuses_other_servers_and_posts_without_video() {
        let other = json!({"media_extended": [{"type": "video", "url": "https://exemple.com/a.mp4"}]});
        assert_eq!(parse("7", &other), None);
        assert_eq!(parse("7", &json!({"tweet": {"text": "rien"}})), None);
    }
}
