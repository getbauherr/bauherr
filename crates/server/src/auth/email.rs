const NAME_MARKS: &str = "_.!#$%&'*+/=?^`{|}~-";

/// Whether Payload's email field would have taken the address.
pub fn valid(email: &str) -> bool {
    let Some((name, domain)) = email.split_once('@') else {
        return false;
    };
    let name_char = |c: char| c.is_ascii_alphanumeric() || NAME_MARKS.contains(c);
    let label = |label: &str| {
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-';
        !label.is_empty()
            && label.chars().all(plain)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let top = domain.rsplit('.').next().unwrap_or_default();
    !email.contains("..")
        && !name.is_empty()
        && name.chars().all(name_char)
        && !name.starts_with('.')
        && !name.ends_with('.')
        && domain.split('.').count() >= 2
        && domain.split('.').all(label)
        && top.len() >= 2
        && top.chars().all(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::valid;

    #[test]
    fn an_address_is_taken_or_refused_as_payload_did() {
        let cases = [
            ("ada@example.com", true),
            ("a@b.de", true),
            ("user.name+alias@example.co.uk", true),
            ("user_name-1@sub.domain.example.org", true),
            ("o'neil!#$%&*/=?^`{|}~@ex--ample.com", true),
            ("", false),
            ("ada", false),
            ("@example.com", false),
            ("ada@", false),
            ("ada@localhost", false),
            ("ada@example.c", false),
            ("ada@example.c0m", false),
            ("ada@@example.com", false),
            ("ada@exa@mple.com", false),
            ("ada lovelace@example.com", false),
            ("\"ada\"@example.com", false),
            (".ada@example.com", false),
            ("ada.@example.com", false),
            ("a..da@example.com", false),
            ("ada@example..com", false),
            ("ada@.example.com", false),
            ("ada@example.com.", false),
            ("ada@-example.com", false),
            ("ada@example-.com", false),
            ("ada@exam_ple.com", false),
            ("adä@example.com", false),
            ("ada@exämple.com", false),
        ];
        for (email, taken) in cases {
            assert_eq!(valid(email), taken, "{email}");
        }
    }
}
