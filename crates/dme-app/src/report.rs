use crate::support;

const LONGEST: usize = 6000;
const LEAST_OF_A_LINE: usize = 1000;
const BREAK: usize = 3;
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
    let details = details.map(scrub).unwrap_or_default();
    let all: Vec<&str> = details.lines().collect();
    let address = |lines: &[&str], cut: bool| format!("{start}{}", encode(&body(lines, cut, language, dota_build)));
    let whole = address(&all, false);
    if whole.len() <= LONGEST || all.is_empty() {
        return whole;
    }
    let mut left = (LONGEST + BREAK).saturating_sub(address(&[""], true).len());
    let size = |line: &str| encoded_len(line) + BREAK;
    let mut most = left.saturating_sub(BREAK);
    let mut lines = all;
    loop {
        for line in &mut lines {
            *line = start_of(line, most);
        }
        if most <= LEAST_OF_A_LINE || lines.iter().map(|line| size(line)).sum::<usize>() <= left {
            break;
        }
        most = most.saturating_sub(100).max(LEAST_OF_A_LINE);
    }
    let fitting = lines
        .iter()
        .take_while(|line| {
            let fits = size(line) <= left;
            left = left.saturating_sub(size(line));
            fits
        })
        .count();
    address(&lines[..fitting], true)
}

fn start_of(line: &str, most: usize) -> &str {
    let mut size = 0;
    let end = line.char_indices().find(|(at, letter)| {
        size += encoded_len(&line[*at..at + letter.len_utf8()]);
        size > most
    });
    end.map_or(line, |(at, _)| &line[..at])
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

fn encode(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if stays(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn encoded_len(text: &str) -> usize {
    text.bytes().map(|byte| if stays(byte) { 1 } else { 3 }).sum()
}

fn stays(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte)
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
        assert_eq!(starts_with_tokens("İstanbul", &['i', '\u{307}', 's'].map(Token::Char), false), Some("İs".len()));
        assert_eq!(starts_with_tokens("İ", &[Token::Char('i')], false), None, "half a letter is no match");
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

    fn details_in(address: &str) -> String {
        let (_, body) = address.split_once("&body=").unwrap();
        let mut bytes = Vec::new();
        let mut rest = body.as_bytes();
        while let [first, after @ ..] = rest {
            if *first == b'%' {
                bytes.push(u8::from_str_radix(std::str::from_utf8(&after[..2]).unwrap(), 16).unwrap());
                rest = &after[2..];
            } else {
                bytes.push(*first);
                rest = after;
            }
        }
        let body = String::from_utf8(bytes).expect("no letter is cut in two");
        body.split("```").nth(1).unwrap_or_default().trim().to_string()
    }

    fn missing_models(count: usize, folder: &str) -> String {
        let error = dme_core::Error::MissingModels((0..count).map(|number| format!("models/items/{folder}/some_hero_item_{number}/some_hero_item_{number}.vmdl_c")).collect());
        format!("Dota 2 Mod Enjoyer 1.3.1\nWhile putting the picks in the game: {error}\n{error:?}\nDota 2 build 7052 in D:\\Dota\nData in {PROFILE_PATH}\\AppData\\Local\\Dota2ModEnjoyer")
    }

    #[test]
    fn an_error_that_names_many_files_keeps_its_start_and_the_lines_after_it() {
        for (folder, title) in [("axe", "Play did not work".to_string()), ("топор", "Не вышло ".repeat(10))] {
            for count in [1, 40, 400, 4000] {
                let url = address_with_profile(&title, Some(&missing_models(count, folder)), None, None, Some(PROFILE_PATH));
                assert!(url.len() <= LONGEST, "{count} {folder}: {}", url.len());
                let details = details_in(&url);
                let lines: Vec<&str> = details.lines().collect();
                assert_eq!(lines[0], "Dota 2 Mod Enjoyer 1.3.1");
                assert!(lines[1].starts_with(&format!("While putting the picks in the game: This copy of Dota does not have the models these picks need: models/items/{folder}/some_hero_item_0/")), "{details}");
                assert!(lines[2].starts_with(&format!("MissingModels([\"models/items/{folder}/some_hero_item_0/")), "{details}");
                assert_eq!(lines[3..5], [r"Dota 2 build 7052 in D:\Dota", r"Data in %USERPROFILE%\AppData\Local\Dota2ModEnjoyer"]);
                assert_eq!(lines.len(), if count == 1 { 5 } else { 6 }, "{details}");
                assert!(count == 1 || url.len() > LONGEST - 300, "{count} {folder}: {}", url.len());
            }
        }
    }

    #[test]
    fn a_long_message_of_a_crash_keeps_its_start_and_the_first_of_where_in_the_code() {
        let trace: Vec<String> = (0..60).map(|number| format!("  {number}: some::function::in::the::code::of::the::app::or::of::a::library")).collect();
        let text = format!("Dota 2 Mod Enjoyer 1.3.1\nSomething went wrong inside the app: {}\n\nWhere in the code:\n{}", "🐉 беда ".repeat(900), trace.join("\n"));
        let url = address_with_profile("The app closed last time", Some(&text), None, None, None);
        assert!(url.len() <= LONGEST, "{}", url.len());
        let details = details_in(&url);
        assert!(details.contains("wrong inside the app: 🐉 беда 🐉 беда") && details.contains("Where in the code:\n  0: some::function") && !details.contains(" 59: "), "{details}");
        assert!(details.ends_with("has all of it."), "{details}");
    }

    #[test]
    fn details_are_cut_only_when_they_do_not_fit_and_a_title_too_long_leaves_them_out() {
        let room = LONGEST - address_with_profile("", Some("a"), None, None, None).len() + 1;
        let fits = address_with_profile("", Some(&"a".repeat(room)), None, None, None);
        assert!(fits.len() == LONGEST && !fits.contains(&encode("cut short")));
        let over = address_with_profile("", Some(&"a".repeat(room + 1)), None, None, None);
        assert!(over.len() <= LONGEST && over.contains(&encode("cut short")));
        let titled = address_with_profile(&"a".repeat(LONGEST), Some("the error"), None, None, None);
        assert!(titled.contains(&encode("**Version:**")) && !titled.contains(&encode("the error")));
        for text in ["", "Az09-_.~", "a b/c?&=#\n", "é…🐉"] {
            assert_eq!(encoded_len(text), encode(text).len());
        }
        assert_eq!((start_of("aéb", 6), start_of("aéb", 7), start_of("aéb", 8)), ("a", "aé", "aéb"));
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
