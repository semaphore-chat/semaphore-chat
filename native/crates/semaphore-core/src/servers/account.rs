//! What this device keeps per account, and per person an account knows: two servers, or two
//! accounts, may know the same user id.

/// What is kept for one account is under this: the server's address and the account.
pub fn account_key(server_url: &str, user_id: &str) -> String {
    format!("{server_url} {user_id}")
}

/// What `account` (an [`account_key`]) keeps about one person: their volume, say.
pub fn person_key(account: &str, user_id: &str) -> String {
    format!("{account} {user_id}")
}

/// Whose entry `key` is, if it is one of `account`'s [`person_key`]s.
pub fn person_of<'a>(account: &str, key: &'a str) -> Option<&'a str> {
    key.strip_prefix(account)?.strip_prefix(' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_kept_per_server_and_account() {
        let account = account_key("https://a.example", "me");
        let key = person_key(&account, "u1");
        assert_eq!(key, "https://a.example me u1");
        assert_eq!(person_of(&account, &key), Some("u1"));
        for other in [
            account_key("https://b.example", "me"),
            account_key("https://a.example", "you"),
            account_key("https://a.example", "m"),
        ] {
            assert_eq!(person_of(&other, &key), None, "{other}");
        }
    }
}
