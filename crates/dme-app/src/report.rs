use crate::support;

const LONGEST: usize = 6000;
const PROFILE: &str = "%USERPROFILE%";

pub fn address(title: &str, details: Option<&str>) -> String {
    address_with_context(title, details, None, None)
}

pub fn address_with_context(title: &str, details: Option<&str>, language: Option<&str>, dota_build: Option<&str>) -> String {
    address_with_profile(title, details, language, dota_build, std::env::var("USERPROFILE").ok().as_deref())
}

fn address_with_profile(title: &str, details: Option<&str>, language: Option<&str>, dota_build: Option<&str>, profile: Option<&str>) -> String {
    let scrub = |text: &str| match profile {
        Some(profile) => profile_out(text, profile),
        None => text.to_string(),
    };
    let title = scrub(title);
    let start = format!("{}/issues/new?title={}&body=", support::REPOSITORY, encode(&title));
    let details = details.map(scrub);
    let mut lines: Vec<&str> = details.as_deref().map(|details| details.lines().collect()).unwrap_or_default();
    loop {
        let cut = details.as_deref().is_some_and(|details| lines.len() < details.lines().count());
        let address = format!("{start}{}", encode(&body(&lines, cut, language, dota_build)));
        if address.len() <= LONGEST || lines.is_empty() {
            return address;
        }
        if lines.len() > 1 {
            lines.truncate(lines.len().saturating_sub(5).max(1));
        } else {
            let line = lines[0];
            let (mut lo, mut hi) = (0usize, line.len());
            let mut best = None;
            while lo < hi {
                let mid = lo + (hi - lo).div_ceil(2);
                let mut boundary = mid;
                while boundary > lo && !line.is_char_boundary(boundary) {
                    boundary -= 1;
                }
                if boundary == lo {
                    break;
                }
                let candidate = format!("{start}{}", encode(&body(&[&line[..boundary]], true, language, dota_build)));
                if candidate.len() <= LONGEST {
                    best = Some(candidate);
                    lo = boundary;
                } else {
                    hi = boundary - 1;
                }
            }
            return best.unwrap_or_else(|| format!("{start}{}", encode(&body(&[], true, language, dota_build))));
        }
    }
}

fn body(details: &[&str], cut: bool, language: Option<&str>, dota_build: Option<&str>) -> String {
    let mut body = String::from("**What happened?**\nWrite here what you did, and what you saw.\n\n");
    if details.is_empty() {
        body.push_str(&format!("**Version:** {}\n", env!("CARGO_PKG_VERSION")));
        if let Some(language) = language.filter(|lang| !lang.trim().is_empty()) {
            body.push_str(&format!("**Language:** {language}\n"));
        }
        if let Some(build) = dota_build.filter(|build| !build.trim().is_empty()) {
            body.push_str(&format!("**Dota build:** {build}\n"));
        }
    } else {
        body.push_str("**Details from the app**\n```\n");
        body.push_str(&details.join("\n"));
        if cut {
            body.push_str("\n… cut short: \"Copy details\" in the app has all of it.");
        }
        body.push_str("\n```\n");
    }
    body
}

pub fn without_the_profile(text: &str) -> String {
    match std::env::var("USERPROFILE") {
        Ok(profile) => profile_out(text, &profile),
        Err(_) => text.to_string(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Token {
    Char(char),
    Sep,
}

fn profile_out(text: &str, profile: &str) -> String {
    let profile = profile.trim_end_matches(['\\', '/']);
    if profile.len() < 4 {
        return text.to_string();
    }
    let wanted: Vec<Token> = profile
        .chars()
        .flat_map(|ch| match ch {
            '\\' | '/' => vec![Token::Sep],
            other => other.to_lowercase().map(Token::Char).collect(),
        })
        .collect();
    let mut out = text.to_string();
    for doubled in [true, false] {
        let mut rest = out.as_str();
        let mut changed = String::with_capacity(out.len());
        while let Some(letter) = rest.chars().next() {
            match starts_with_tokens(rest, &wanted, doubled) {
                Some(bytes) => {
                    changed.push_str(PROFILE);
                    rest = &rest[bytes..];
                }
                None => {
                    changed.push(letter);
                    rest = &rest[letter.len_utf8()..];
                }
            }
        }
        out = changed;
    }
    out
}

fn starts_with_tokens(text: &str, wanted: &[Token], doubled_sep: bool) -> Option<usize> {
    let (mut found, mut bytes) = (0, 0);
    while found < wanted.len() {
        let rest = &text[bytes..];
        match wanted[found] {
            Token::Sep => {
                if doubled_sep {
                    if rest.starts_with("\\\\") {
                        bytes += 2;
                    } else if rest.starts_with('/') {
                        bytes += 1;
                    } else {
                        return None;
                    }
                } else if rest.starts_with('\\') || rest.starts_with('/') {
                    bytes += 1;
                } else {
                    return None;
                }
                found += 1;
            }
            Token::Char(_) => {
                let letter = rest.chars().next()?;
                for lower in letter.to_lowercase() {
                    if wanted.get(found) != Some(&Token::Char(lower)) {
                        return None;
                    }
                    found += 1;
                }
                bytes += letter.len_utf8();
            }
        }
    }
    Some(bytes)
}

#[cfg(test)]
fn starts_with(text: &str, wanted: &[char]) -> Option<usize> {
    let tokens: Vec<Token> = wanted.iter().map(|&ch| Token::Char(ch)).collect();
    starts_with_tokens(text, &tokens, false)
}

fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => encoded.push(char::from(byte)),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

pub fn title_of(said: &str) -> String {
    let first = said.split_inclusive(". ").next().unwrap_or(said).trim().trim_end_matches('.');
    let mut title: String = first.chars().take(90).collect();
    if first.chars().count() > 90 {
        title.push('…');
    }
    title
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE_PATH: &str = r"D:\People\Анна Smith";

    #[test]
    fn the_players_own_folders_are_not_named_by_their_path() {
        let details = "Data in D:\\People\\Анна Smith\\AppData\\Local\\Dota2ModEnjoyer\nWhile reading d:\\people\\анна smith\\Downloads\\x and D:/People/Анна Smith/y";
        let out = profile_out(details, PROFILE_PATH);
        assert_eq!(out, "Data in %USERPROFILE%\\AppData\\Local\\Dota2ModEnjoyer\nWhile reading %USERPROFILE%\\Downloads\\x and %USERPROFILE%/y");
        assert!(!out.to_lowercase().contains("анна"));
        assert_eq!(profile_out(r"D:\People\Анна Smith\x", r"D:\People\Анна Smith\"), r"%USERPROFILE%\x");
        assert_eq!(profile_out(r"C:\Games\Dota", "C:"), r"C:\Games\Dota");
        assert_eq!(profile_out("nothing of theirs", PROFILE_PATH), "nothing of theirs");
    }

    #[test]
    fn a_name_with_a_letter_that_is_two_in_lower_case_is_not_named_either() {
        let profile = r"D:\People\İbrahim Işık";
        let out = profile_out(r"Data in D:\People\İbrahim Işık\AppData\Local\Dota2ModEnjoyer and d:/PEOPLE/İbrahim Işık/x", profile);
        assert_eq!(out, r"Data in %USERPROFILE%\AppData\Local\Dota2ModEnjoyer and %USERPROFILE%/x");
        assert_eq!(profile_out(r"D:\People\İbrahim", profile), r"D:\People\İbrahim");
        assert_eq!(starts_with("İstanbul", &['i', '\u{307}', 's']), Some("İs".len()));
        assert_eq!(starts_with("İ", &['i']), None, "half a letter is no match");
    }

    #[test]
    fn an_address_has_only_what_an_address_may_have() {
        assert_eq!(encode("Az09-_.~"), "Az09-_.~");
        assert_eq!(encode("a b/c?&=#\n"), "a%20b%2Fc%3F%26%3D%23%0A");
        assert_eq!(encode("é…"), "%C3%A9%E2%80%A6");
    }

    #[test]
    fn a_report_is_a_new_issue_on_the_projects_page_with_what_happened_written_in() {
        let address = address("Play did not work", Some("Dota 2 Mod Enjoyer 0.2.3\nWhile putting the picks in the game: could not write"));
        assert!(address.starts_with(&format!("{}/issues/new?title=Play%20did%20not%20work&body=", support::REPOSITORY)));
        assert!(address.contains(&encode("While putting the picks in the game: could not write")));
        assert!(address.contains(&encode("**What happened?**")));
        assert!(!address.contains(' ') && !address.contains('\n'));
        assert!(super::address("A problem", None).contains(&encode(&format!("**Version:** {}", env!("CARGO_PKG_VERSION")))));
    }

    #[test]
    fn long_details_are_cut_short_to_fit_an_address() {
        let long: Vec<String> = (0..2000).map(|number| format!("   {number}: some::function::in::the::code")).collect();
        let address = address("Something went wrong inside the app", Some(&long.join("\n")));
        assert!(address.len() <= LONGEST, "{}", address.len());
        assert!(address.contains(&encode("   0: some::function")) && !address.contains(&encode("   1999: some")));
        assert!(address.contains(&encode("cut short")));
    }

    #[test]
    fn a_title_is_the_first_sentence_of_what_was_said() {
        assert_eq!(title_of("Windows did not let the app change one of Dota's files. Another program may be using it."), "Windows did not let the app change one of Dota's files");
        assert_eq!(title_of("Dota 2 is running. Close it and try again."), "Dota 2 is running");
        let long = "a".repeat(200);
        assert_eq!(title_of(&long).chars().count(), 91);
    }

    #[test]
    fn debug_doubled_backslashes_mixed_slashes_and_titles_never_leak_the_profile() {
        let debug_error = format!(
            "{:?}",
            dme_core::Error::io(
                "write",
                std::path::Path::new(r"D:\People\Анна Smith\AppData\Local\Dota2ModEnjoyer\picks.json"),
                std::io::Error::from_raw_os_error(5),
            )
        );
        let scrubbed = profile_out(&debug_error, PROFILE_PATH);
        assert!(scrubbed.contains("%USERPROFILE%"), "{scrubbed}");
        assert!(!scrubbed.to_lowercase().contains("анна"), "Debug path leaked username: {scrubbed}");

        let mixed = profile_out(r"D:\People/Анна Smith\Downloads and D:/People\Анна Smith/x", PROFILE_PATH);
        assert_eq!(mixed, r"%USERPROFILE%\Downloads and %USERPROFILE%/x");

        let url = address_with_profile(
            r"could not write D:\People\Анна Smith\AppData\Local\picks.json: access denied",
            Some(&debug_error),
            None,
            None,
            Some(PROFILE_PATH),
        );
        assert!(url.contains(&encode("%USERPROFILE%")), "{url}");
        assert!(!url.contains(&encode("Анна")), "title leaked username: {url}");
        assert!(!url.contains(&encode("Smith")), "title leaked username: {url}");

        let manual = address_with_profile("", None, Some("ru"), Some("7035"), Some(PROFILE_PATH));
        assert!(manual.contains(&encode("**Language:** ru")));
        assert!(manual.contains(&encode("**Dota build:** 7035")));
    }

    #[test]
    fn a_single_oversized_detail_line_is_cut_at_a_utf8_boundary_instead_of_dropped() {
        let single_line = "Ошибка_".repeat(800);
        let url = address_with_profile("Single line failure", Some(&single_line), None, None, None);
        assert!(url.len() <= LONGEST, "{}", url.len());
        assert!(url.contains(&encode("Ошибка_")), "prefix of oversized single line is kept");
        assert!(url.contains(&encode("cut short")), "truncation note is kept");
    }
}
