//! Turns noisy video titles and channel names into clean tag values, and
//! builds comparison keys used to spot songs that are already in the library.
//!
//! Video titles look like `Artist - Song (Official Video)`,
//! `ARTIST 'Song' M/V` (common for K-pop) or `[MV] Artist _ Song`. Promotional
//! noise is removed, while real versions ("Remix", "Live", "Japanese ver.")
//! are kept: they are different recordings and must not count as duplicates.

/// Words that mark a bracketed group or suffix as promotional noise.
const NOISE_WORDS: &[&str] = &[
    "official",
    "video",
    "audio",
    "lyric",
    "lyrics",
    "mv",
    "m/v",
    "visualizer",
    "visualiser",
    "hd",
    "hq",
    "4k",
    "color coded",
    "eng sub",
];

/// Words that mark a group as a distinct version of the song.
const VERSION_WORDS: &[&str] = &[
    "remix",
    "live",
    "acoustic",
    "sped up",
    "slowed",
    "reverb",
    "instrumental",
    "inst.",
    "cover",
    "version",
    "ver.",
    "ver)",
    "edit",
    "mix",
    "remaster",
    "demo",
    "karaoke",
    "piano",
    "orchestra",
    "unplugged",
    "extended",
    "japanese",
    "english",
    "korean",
    "chinese",
    "spanish",
];

/// Trailing phrases removed from titles (checked longest first).
const NOISE_SUFFIXES: &[&str] = &[
    "official music video",
    "official lyric video",
    "official lyrics video",
    "official visualizer",
    "official video",
    "official audio",
    "official mv",
    "official m/v",
    "music video",
    "lyric video",
    "lyrics video",
    "visualizer",
    "lyrics",
    "m/v",
    "mv",
];

/// Separators between artist and title in video titles.
const ARTIST_SEPARATORS: &[&str] = &[" - ", " – ", " — ", " _ ", " | "];

/// Bracket pairs that may enclose noise or version groups.
const BRACKETS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('【', '】'), ('「', '」')];

/// Quote pairs used around song names, e.g. `TWICE 'FANCY' M/V`.
const QUOTES: &[(char, char)] = &[('\'', '\''), ('‘', '’'), ('"', '"'), ('“', '”')];

/// Channel name suffixes that are not part of the artist name.
const CHANNEL_SUFFIXES: &[&str] = &[" - Topic", "VEVO", " Official", " official"];

/// Markers that start a featured-artist credit.
const FEATURE_MARKERS: &[&str] = &[" feat. ", " feat ", " ft. ", " ft ", " featuring "];

/// Artist and title guessed from a video title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTitle {
    pub artist: Option<String>,
    pub title: String,
}

/// Cleans a song title: drops promotional groups and suffixes, keeps
/// version markers. Never returns an empty string for a non-empty input.
pub fn clean_title(raw: &str) -> String {
    let without_groups = remove_groups(raw, |group| is_noise(group) && !is_version(group));
    let mut text = collapse_spaces(&without_groups);
    loop {
        let stripped = strip_noise_suffix(&text);
        if stripped == text {
            break;
        }
        text = stripped;
    }
    let text = trim_separators(&text);
    if text.is_empty() {
        collapse_spaces(raw)
    } else {
        text
    }
}

/// Guesses artist and title from a video title.
pub fn parse_video_title(raw: &str) -> ParsedTitle {
    let cleaned = clean_title(raw);
    if let Some(parsed) = split_quoted(&cleaned) {
        return parsed;
    }
    for separator in ARTIST_SEPARATORS {
        if let Some((artist, title)) = cleaned.split_once(separator) {
            let artist = trim_separators(artist);
            let title = trim_separators(title);
            if !artist.is_empty() && !title.is_empty() {
                return ParsedTitle {
                    artist: Some(artist),
                    title,
                };
            }
        }
    }
    ParsedTitle {
        artist: None,
        title: cleaned,
    }
}

/// Removes channel decorations such as " - Topic" or "VEVO".
pub fn clean_channel(raw: &str) -> Option<String> {
    let mut name = raw.trim().to_string();
    for suffix in CHANNEL_SUFFIXES {
        if let Some(stripped) = name.strip_suffix(suffix)
            && !stripped.trim().is_empty()
        {
            name = stripped.trim().to_string();
        }
    }
    (!name.is_empty()).then_some(name)
}

/// Comparison key of a title: lowercase, no accents, no punctuation, no
/// featured artists and no bracketed extras except version markers.
pub fn title_key(title: &str) -> String {
    let title = remove_groups(title, |group| !is_version(group));
    key(&strip_feature(&title))
}

/// Comparison key of an artist name, without bracketed extras such as the
/// native-script name in `IU(아이유)`.
pub fn artist_key(artist: &str) -> String {
    let artist = remove_groups(artist, |_| true);
    key(&strip_feature(&artist))
}

/// True when two artist keys plausibly name the same act, allowing one to
/// contain the other (e.g. `bts` and `bts bangtan boys`, or a duet).
pub fn artists_match(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    a == b || contains_words(a, b) || contains_words(b, a)
}

/// True when every word of `needle` appears, in order, in `haystack`.
fn contains_words(haystack: &str, needle: &str) -> bool {
    let haystack = format!(" {haystack} ");
    haystack.contains(&format!(" {needle} "))
}

fn key(text: &str) -> String {
    let folded: String = text
        .chars()
        .flat_map(char::to_lowercase)
        .map(fold_accent)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    collapse_spaces(&folded)
}

/// Maps common accented Latin letters to their base letter.
fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        'ý' | 'ÿ' => 'y',
        other => other,
    }
}

fn strip_feature(text: &str) -> String {
    let lower = text.to_lowercase();
    let cut = FEATURE_MARKERS
        .iter()
        .filter_map(|marker| lower.find(marker))
        .min();
    match cut {
        // `to_lowercase` can change byte lengths; only cut on a valid boundary.
        Some(index) if text.is_char_boundary(index) && lower.len() == text.len() => {
            text[..index].to_string()
        }
        _ => text.to_string(),
    }
}

fn is_noise(group: &str) -> bool {
    let lower = group.to_lowercase();
    NOISE_WORDS.iter().any(|word| has_word(&lower, word))
}

fn is_version(group: &str) -> bool {
    let lower = group.to_lowercase();
    VERSION_WORDS.iter().any(|word| has_word(&lower, word))
}

/// Word match that does not fire inside longer words ("live" in "olive").
fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        boundary(before) && (boundary(after) || !word.ends_with(char::is_alphanumeric))
    })
}

/// Removes bracketed groups for which `drop` returns true. Unbalanced
/// brackets are kept as text.
fn remove_groups(text: &str, drop: impl Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((start, open, close)) = rest.char_indices().find_map(|(i, c)| {
        BRACKETS
            .iter()
            .find(|(open, _)| *open == c)
            .map(|(open, close)| (i, *open, *close))
    }) {
        let after_open = start + open.len_utf8();
        match rest[after_open..].find(close) {
            Some(len) => {
                let end = after_open + len + close.len_utf8();
                let group = &rest[start..end];
                out.push_str(&rest[..start]);
                if !drop(group) {
                    out.push_str(group);
                } else {
                    out.push(' ');
                }
                rest = &rest[end..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

fn strip_noise_suffix(text: &str) -> String {
    let lower = text.to_lowercase();
    if lower.len() != text.len() {
        return text.to_string();
    }
    for suffix in NOISE_SUFFIXES {
        if let Some(head) = lower.strip_suffix(suffix) {
            let boundary = head
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            if boundary && !head.trim().is_empty() {
                return trim_separators(&text[..head.len()]);
            }
        }
    }
    text.to_string()
}

/// `ARTIST 'Song' rest` → artist `ARTIST`, title `Song rest`.
fn split_quoted(text: &str) -> Option<ParsedTitle> {
    for (open, close) in QUOTES {
        let Some(start) = text.find(*open) else {
            continue;
        };
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| !c.is_whitespace()) {
            continue;
        }
        let inner_start = start + open.len_utf8();
        let Some(len) = text[inner_start..].find(*close) else {
            continue;
        };
        let inner_end = inner_start + len;
        let after = text[inner_end + close.len_utf8()..].chars().next();
        if after.is_some_and(char::is_alphanumeric) {
            continue;
        }
        let artist = trim_separators(&text[..start]);
        let song = text[inner_start..inner_end].trim();
        let rest = trim_separators(&text[inner_end + close.len_utf8()..]);
        if artist.is_empty() || song.is_empty() {
            continue;
        }
        let title = if rest.is_empty() {
            song.to_string()
        } else {
            format!("{song} {rest}")
        };
        return Some(ParsedTitle {
            artist: Some(artist),
            title,
        });
    }
    None
}

fn trim_separators(text: &str) -> String {
    text.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | '|' | '/' | ':')
    })
    .to_string()
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn promotional_noise_is_removed() {
        assert_eq!(
            clean_title("Lose Yourself (Official Video)"),
            "Lose Yourself"
        );
        assert_eq!(
            clean_title("Mockingbird [Official Music Video]"),
            "Mockingbird"
        );
        assert_eq!(clean_title("Dynamite Official MV"), "Dynamite");
        assert_eq!(clean_title("Hype Boy | Official Video"), "Hype Boy");
        assert_eq!(clean_title("Song (Lyrics) [HD]"), "Song");
    }

    #[test]
    fn versions_are_kept() {
        assert_eq!(clean_title("Song (Remix)"), "Song (Remix)");
        assert_eq!(
            clean_title("Song (Live at Wembley)"),
            "Song (Live at Wembley)"
        );
        assert_eq!(
            clean_title("FANCY (Japanese ver.)"),
            "FANCY (Japanese ver.)"
        );
        assert_eq!(
            clean_title("Song (Official Live Video)"),
            "Song (Official Live Video)"
        );
    }

    #[test]
    fn titles_made_only_of_noise_are_kept() {
        assert_eq!(clean_title("Official Video"), "Official Video");
        assert_eq!(clean_title("MV"), "MV");
    }

    #[test]
    fn dash_titles_split_into_artist_and_title() {
        let parsed = parse_video_title("Eminem - Lose Yourself (Official Video)");
        assert_eq!(parsed.artist.as_deref(), Some("Eminem"));
        assert_eq!(parsed.title, "Lose Yourself");
    }

    #[test]
    fn kpop_quoted_titles_are_understood() {
        let parsed = parse_video_title("TWICE \"FANCY\" M/V");
        assert_eq!(parsed.artist.as_deref(), Some("TWICE"));
        assert_eq!(parsed.title, "FANCY");

        let parsed = parse_video_title("BTS (방탄소년단) 'Dynamite' Official MV");
        assert_eq!(parsed.artist.as_deref(), Some("BTS (방탄소년단)"));
        assert_eq!(parsed.title, "Dynamite");

        let parsed = parse_video_title("[MV] IU(아이유) _ Blueming(블루밍)");
        assert_eq!(parsed.artist.as_deref(), Some("IU(아이유)"));
        assert_eq!(parsed.title, "Blueming(블루밍)");
    }

    #[test]
    fn apostrophes_are_not_quotes() {
        let parsed = parse_video_title("Don't Stop Me Now");
        assert_eq!(parsed.artist, None);
        assert_eq!(parsed.title, "Don't Stop Me Now");
    }

    #[test]
    fn channels_lose_decorations() {
        assert_eq!(clean_channel("Eminem - Topic").as_deref(), Some("Eminem"));
        assert_eq!(clean_channel("EminemVEVO").as_deref(), Some("Eminem"));
        assert_eq!(clean_channel("VEVO").as_deref(), Some("VEVO"));
        assert_eq!(clean_channel("   "), None);
    }

    #[test]
    fn keys_ignore_case_accents_features_and_extras() {
        assert_eq!(title_key("Canción Bonita"), title_key("cancion bonita"));
        assert_eq!(title_key("Blueming(블루밍)"), title_key("Blueming"));
        assert_eq!(title_key("Song (feat. Someone)"), title_key("Song"));
        assert_eq!(title_key("Song feat. Someone"), title_key("song"));
        assert_ne!(title_key("Song (Remix)"), title_key("Song"));
        assert_eq!(artist_key("IU(아이유)"), "iu");
        assert_eq!(title_key("사랑해"), "사랑해");
    }

    #[test]
    fn artist_matching_allows_containment_of_whole_words() {
        assert!(artists_match("bts", "bts"));
        assert!(artists_match("eminem rihanna", "eminem"));
        assert!(!artists_match("iu", "iucky"));
        assert!(!artists_match("", "eminem"));
    }
}
