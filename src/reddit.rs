//! Reddit bloque ses pages aux visiteurs sans compte, mais pas son lecteur intégrable
//! (embed.reddit.com), prévu pour les autres sites : il donne l'adresse de la vidéo.

use serde_json::Value;

use crate::tools::Tools;

pub struct Found {
    /// Adresse à confier à yt-dlp.
    pub url: String,
    /// Titre et numéro du post, pour nommer le fichier.
    pub name: String,
}

#[derive(Debug, PartialEq)]
enum Link<'a> {
    Post(&'a str),
    Video(&'a str),
    Share,
}

/// `None` si le lien ne vient pas de Reddit ou si Reddit ne répond pas.
pub fn find(url: &str, tools: &Tools) -> Option<Result<Found, String>> {
    let resolved;
    let post = match parse_link(url)? {
        Link::Video(id) => {
            return Some(Ok(Found {
                url: manifest(id),
                name: format!("Reddit [{id}]"),
            }));
        }
        Link::Post(id) => id,
        Link::Share => {
            resolved = tools.redirect_target(url)?;
            match parse_link(&resolved)? {
                Link::Post(id) => id,
                _ => return None,
            }
        }
    };

    // Reddit accepte n'importe quel nom de communauté tant que le numéro du post est bon.
    let title = tools
        .http_get(&format!(
            "https://www.reddit.com/oembed?url=https://www.reddit.com/r/all/comments/{post}/"
        ))
        .and_then(|body| serde_json::from_slice::<Value>(&body).ok())
        .and_then(|reply| Some(reply["title"].as_str()?.to_string()))
        .unwrap_or_else(|| "Reddit".into());

    let mut id = post.to_string();
    // Un partage d'un autre post renvoie vers l'original.
    for _ in 0..3 {
        let page = tools.http_get(&format!("https://embed.reddit.com/r/all/comments/{id}/"))?;
        let target = target(&String::from_utf8_lossy(&page))?;
        let url = match parse_link(&target) {
            Some(Link::Video(video)) => manifest(video),
            Some(Link::Post(other)) if other != id => {
                id = other.to_string();
                continue;
            }
            Some(_) => return Some(Err("ce post Reddit ne contient pas de vidéo".into())),
            // Lien vers un autre site (YouTube...) : yt-dlp saura quoi en faire.
            None => target,
        };
        return Some(Ok(Found {
            url,
            name: format!("{title} [{post}]"),
        }));
    }
    None
}

fn manifest(video: &str) -> String {
    format!("https://v.redd.it/{video}/DASHPlaylist.mpd")
}

fn parse_link(url: &str) -> Option<Link<'_>> {
    let (host, path) = url.split_once("://")?.1.split_once('/')?;
    let host = host.to_ascii_lowercase();
    let path = path.split(['?', '#']).next()?;
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let after = |name: &str| {
        let at = parts.iter().position(|p| *p == name)?;
        parts.get(at + 1).copied().filter(|id| is_id(id))
    };
    match host.as_str() {
        "v.redd.it" => parts.first().filter(|id| is_id(id)).map(|id| Link::Video(id)),
        "redd.it" => parts.first().filter(|id| is_id(id)).map(|id| Link::Post(id)),
        _ if host == "reddit.com" || host.ends_with(".reddit.com") => after("comments")
            .map(Link::Post)
            .or_else(|| after("video").map(Link::Video))
            .or_else(|| after("s").map(|_| Link::Share)),
        _ => None,
    }
}

fn is_id(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Champ « url » du post, dans le JSON placé en attribut HTML par la page.
fn target(page: &str) -> Option<String> {
    let page = page.replace("&quot;", "\"").replace("&amp;", "&");
    let json = page.split_once("\"post\":")?.1;
    let post: Value = serde_json::Deserializer::from_str(json)
        .into_iter()
        .next()?
        .ok()?;
    let url = post["url"].as_str()?;
    url.starts_with("https://").then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_reddit_links() {
        let post = Some(Link::Post("6rrwyj"));
        assert_eq!(parse_link("https://www.reddit.com/r/videos/comments/6rrwyj/titre/?a=b"), post);
        assert_eq!(parse_link("https://old.reddit.com/user/x/comments/6rrwyj"), post);
        assert_eq!(parse_link("https://redd.it/6rrwyj"), post);
        assert_eq!(parse_link("https://v.redd.it/zv89"), Some(Link::Video("zv89")));
        assert_eq!(parse_link("https://www.reddit.com/video/zv89"), Some(Link::Video("zv89")));
        assert_eq!(parse_link("https://www.reddit.com/r/aww/s/AbC12"), Some(Link::Share));
        assert_eq!(parse_link("https://www.reddit.com/r/aww/"), None);
        assert_eq!(parse_link("https://pasreddit.com/r/aww/comments/6rrwyj/"), None);
    }

    #[test]
    fn reads_the_embed_page() {
        let page = r#"<x data="{&quot;post&quot;:{&quot;id&quot;:&quot;t3_a&quot;,&quot;url&quot;:&quot;https://v.redd.it/zv89&quot;},&quot;b&quot;:1}">"#;
        assert_eq!(target(page).unwrap(), "https://v.redd.it/zv89");
        assert_eq!(target("<h1>Page not found</h1>"), None);
    }
}
