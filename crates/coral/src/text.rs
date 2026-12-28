//! words out of markup, and spans of time in words

/// the text of html or xml: without the tags, with the letters that `&name;` stands for
pub fn tags_off(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => o.push(c),
            _ => {}
        }
    }
    let mut r = String::with_capacity(o.len());
    let mut rest = o.as_str();
    while let Some(i) = rest.find('&') {
        r.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(e) = rest.find(';').filter(|e| *e < 12) else {
            r.push('&');
            rest = &rest[1..];
            continue;
        };
        let n = &rest[1..e];
        let c = match n {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "laquo" => Some('«'),
            "raquo" => Some('»'),
            "hellip" => Some('…'),
            "shy" => Some('\u{ad}'),
            _ => n
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => n.parse().ok(),
                })
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => r.push(c),
            None => r.push_str(&rest[..=e]),
        }
        rest = &rest[e + 1..];
    }
    r.push_str(rest);
    r.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('\u{ad}', "")
}

/// seconds as a clock shows them: 01:05, 1:02:05
pub fn hms(s: i64) -> String {
    let s = s.max(0);
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_words() {
        assert_eq!(
            tags_off("<p>a &amp; b&nbsp;<b>c</b> &#x41;&#66; &nosuch; &</p>"),
            "a & b c AB &nosuch; &"
        );
    }
}
