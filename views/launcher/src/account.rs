//! The account database (`/etc/passwd`): the login shell of the user the launcher runs
//! as. It is what the shell rows start (finding F71): never a shell named in this crate,
//! and never `$SHELL`, which any program that started the launcher could have set.

/// The login shell of the account with this uid: the seventh field of its line. `None`
/// when the account is not in the database or its line names no shell.
pub fn login_shell(passwd: &str, uid: u32) -> Option<String> {
    passwd.lines().find_map(|line| {
        let f: Vec<&str> = line.split(':').collect();
        (f.len() == 7 && f[2].parse() == Ok(uid) && !f[6].is_empty()).then(|| f[6].to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seventh_field_of_the_line_with_the_uid() {
        let db = "root:x:0:0:root:/root:/bin/one\n# a comment\nbroken line\nuser:x:1000:1000:A User,,,:/home/user:/usr/bin/two\nnone:x:1001:1001::/home/none:\nlate:x:1000:1000::/home/late:/bin/three\n";
        assert_eq!(login_shell(db, 0).as_deref(), Some("/bin/one"));
        // The first line of a uid is the account.
        assert_eq!(login_shell(db, 1000).as_deref(), Some("/usr/bin/two"));
        // No shell named, no such account, no database.
        assert_eq!(login_shell(db, 1001), None);
        assert_eq!(login_shell(db, 7), None);
        assert_eq!(login_shell("", 0), None);
        // A name that looks like a uid is not one.
        assert_eq!(login_shell("1000:x:5:5::/:/bin/four\n", 1000), None);
    }
}
