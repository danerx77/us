//! Minimalne dopasowywanie wzorców z gwiazdką `*` (bez `?`, bez regexów).
//!
//! To celowy odpowiednik semantyki USB Disk Ejector:
//! `/REMOVENAME "*SANDISK"` trafia w każdą nazwę zawierającą „SANDISK”
//! (porównanie bez względu na wielkość liter). Prostota > pełny glob:
//! brak zależności, przewidywalne zachowanie, łatwe testy jednostkowe.

/// Dopasowuje `text` do wzorca `pattern` (tylko `*` jako wildcard), bez względu na wielkość liter.
/// Wzorzec bez `*` musi pasować do całego tekstu.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_match_chars(&p, &t)
}

fn glob_match_chars(p: &[char], t: &[char]) -> bool {
    // Iteracyjne dopasowywanie z nawracaniem do ostatniej gwiazdki (algorytm liniowy w praktyce).
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_p, mut star_t): (Option<usize>, usize) = (None, 0);

    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if pi < p.len() && chars_eq_ignore_case(p[pi], t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_p {
            // Gwiazdka pochłania o jeden znak więcej.
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn chars_eq_ignore_case(a: char, b: char) -> bool {
    a == b
        || a
            .to_lowercase()
            .eq(b.to_lowercase())
}

/// Czy wzorzec jest „częściowy” (zawiera `*`) — CLI używa tego do doboru komunikatów.
pub fn is_partial(pattern: &str) -> bool {
    pattern.contains('*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_case_insensitive() {
        assert!(glob_match("sandisk", "SanDisk"));
        assert!(glob_match("SANDISK", "sandisk"));
        assert!(!glob_match("sandisk", "SanDisk Ultra"));
    }

    #[test]
    fn wildcard_substring_like_usb_disk_ejector() {
        assert!(glob_match("*SANDISK", "SanDisk Ultra USB"));
        assert!(glob_match("*SANDISK*", "SANDISK1234"));
        assert!(glob_match("San*", "SanDisk"));
        assert!(glob_match("*", "dowolny tekst"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("*SANDISK*", "Kingston DataTraveler"));
    }

    #[test]
    fn empty_pattern_only_matches_empty() {
        assert!(glob_match("", ""));
        assert!(!glob_match("", "x"));
    }
}
