//! Windows' half of [`crate::update::check_private_dir`]: a folder is this user's own when its
//! owner is this user and its access list lets nobody else change it.
//!
//! Unix answers with the owner and `mode & 0o022`. Windows has no mode bits: the folder's owner
//! SID and its DACL say the same thing. [`judge`] is that decision, as a pure function of the
//! SIDs (as `S-1-...` text) and access entries, so it is tested on any OS; [`read`] (Windows
//! only) fetches them with `GetNamedSecurityInfoW` and the process token.
//!
//! **Who else may write.** `SYSTEM` and `BUILTIN\Administrators` can take any file anyway (they
//! are the Windows equivalent of root), so an entry granting them write access is accepted, as is
//! `CREATOR OWNER` and `OWNER RIGHTS` (both mean the owner, who must be this user). Any other SID
//! with an allow entry carrying a right that changes the folder's contents or its security
//! (`Users`, `Authenticated Users`, `Everyone`, another account) refuses the folder. Inherit-only
//! entries don't apply to the folder itself; they shape what is created inside, which the updater
//! does not trust either: it reads back what it wrote. Deny entries are ignored (they only take
//! rights away). A folder with no DACL at all grants everyone everything, and is refused.

/// `SYSTEM`.
const LOCAL_SYSTEM: &str = "S-1-5-18";
/// `BUILTIN\Administrators`.
const ADMINISTRATORS: &str = "S-1-5-32-544";
/// `CREATOR OWNER`: replaced by the creator's SID in the entries a new child inherits.
const CREATOR_OWNER: &str = "S-1-3-0";
/// `OWNER RIGHTS`: the rights the current owner gets.
const OWNER_RIGHTS: &str = "S-1-3-4";

/// `ACCESS_ALLOWED_ACE_TYPE`.
pub const ACCESS_ALLOWED: u8 = 0;
/// The other entry kinds that grant rights: `ACCESS_ALLOWED_OBJECT_ACE_TYPE`,
/// `ACCESS_ALLOWED_CALLBACK_ACE_TYPE`, `ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE`. Plain folders
/// don't carry them; one that does is not judged further, but refused.
const OTHER_ALLOWS: [u8; 3] = [5, 9, 11];
/// `INHERIT_ONLY_ACE`.
pub const INHERIT_ONLY: u8 = 0x08;

/// The rights that let a holder change a folder: add a file (`FILE_ADD_FILE`, the same bit as
/// `FILE_WRITE_DATA`), add a subfolder (`FILE_ADD_SUBDIRECTORY`/`FILE_APPEND_DATA`), delete inside
/// it (`FILE_DELETE_CHILD`), write its attributes (`FILE_WRITE_EA`, `FILE_WRITE_ATTRIBUTES`),
/// delete or rename it (`DELETE`), or change who may (`WRITE_DAC`, `WRITE_OWNER`), plus the
/// generic rights that include them (`GENERIC_WRITE`, `GENERIC_ALL`).
pub const WRITE_RIGHTS: u32 = 0x0000_0002 // FILE_ADD_FILE / FILE_WRITE_DATA
    | 0x0000_0004 // FILE_ADD_SUBDIRECTORY / FILE_APPEND_DATA
    | 0x0000_0010 // FILE_WRITE_EA
    | 0x0000_0040 // FILE_DELETE_CHILD
    | 0x0000_0100 // FILE_WRITE_ATTRIBUTES
    | 0x0001_0000 // DELETE
    | 0x0004_0000 // WRITE_DAC
    | 0x0008_0000 // WRITE_OWNER
    | 0x4000_0000 // GENERIC_WRITE
    | 0x1000_0000; // GENERIC_ALL

/// One access control entry, as [`judge`] needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `ACE_HEADER::AceType`.
    pub kind: u8,
    /// `ACE_HEADER::AceFlags`.
    pub flags: u8,
    pub mask: u32,
    /// The trustee, as `S-1-...` text.
    pub sid: String,
}

/// A folder's security, as [`judge`] needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Security {
    /// The owner, as `S-1-...` text.
    pub owner: String,
    /// `None`: the folder has no DACL (everyone may do anything).
    pub entries: Option<Vec<Entry>>,
}

/// Whether `security` makes `folder` this `user`'s own (both SIDs as text). The error says why
/// not, for the log and the settings row.
pub fn judge(folder: &str, user: &str, security: &Security) -> Result<(), String> {
    if !security.owner.eq_ignore_ascii_case(user) {
        return Err(format!(
            "{folder} belongs to another user, so the app won't update itself there"
        ));
    }
    let Some(entries) = &security.entries else {
        return Err(format!(
            "{folder} has no access list, so anyone can write in it; the app won't update itself there"
        ));
    };
    let trusted = |sid: &str| {
        [
            user,
            LOCAL_SYSTEM,
            ADMINISTRATORS,
            CREATOR_OWNER,
            OWNER_RIGHTS,
        ]
        .iter()
        .any(|trusted| trusted.eq_ignore_ascii_case(sid))
    };
    if entries
        .iter()
        .any(|entry| OTHER_ALLOWS.contains(&entry.kind) && entry.flags & INHERIT_ONLY == 0)
    {
        return Err(format!(
            "{folder} has an access list the app can't judge, so it won't update itself there"
        ));
    }
    let other_writer = entries.iter().find(|entry| {
        entry.kind == ACCESS_ALLOWED
            && entry.flags & INHERIT_ONLY == 0
            && entry.mask & WRITE_RIGHTS != 0
            && !trusted(&entry.sid)
    });
    match other_writer {
        Some(entry) => Err(format!(
            "other users ({}) can write in {folder}, so the app won't update itself there",
            entry.sid
        )),
        None => Ok(()),
    }
}

/// `dir`'s owner and DACL, and this process's user, from Windows.
#[cfg(windows)]
pub fn read(dir: &std::path::Path) -> Result<(String, Security), String> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        DACL_SECURITY_INFORMATION, GetAce, GetAclInformation, GetTokenInformation,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// A SID as `S-1-...` text.
    fn sid_text(sid: PSID) -> Option<String> {
        let mut text: *mut u16 = std::ptr::null_mut();
        // SAFETY: `sid` is a valid SID; `text` is freed with LocalFree below.
        if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 || text.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated string Windows allocated.
        let length = (0..).take_while(|&i| unsafe { *text.add(i) } != 0).count();
        // SAFETY: `length` u16s are readable at `text`.
        let result = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) });
        // SAFETY: allocated by ConvertSidToStringSidW.
        unsafe { LocalFree(text.cast()) };
        Some(result)
    }

    // This process's user.
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: the pseudo-handle of this process; `token` is closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(format!(
            "cannot read this process's user: {}",
            std::io::Error::last_os_error()
        ));
    }
    let mut size = 0u32;
    // SAFETY: a size query.
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut size) };
    // u64s, so the buffer is aligned for TOKEN_USER.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8).max(1)];
    // SAFETY: `buffer` holds at least `size` bytes.
    let read = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        )
    };
    // SAFETY: opened above.
    unsafe { CloseHandle(token) };
    if read == 0 {
        return Err(format!(
            "cannot read this process's user: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: Windows filled the buffer with a TOKEN_USER.
    let user_sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let user = sid_text(user_sid).ok_or("cannot read this process's user")?;

    // The folder's owner and DACL.
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut owner: PSID = std::ptr::null_mut();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: valid string; the out-pointers point into `descriptor`, freed below.
    let status = unsafe {
        GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "cannot read who may write in {}: {}",
            dir.display(),
            std::io::Error::from_raw_os_error(status as i32)
        ));
    }
    let result = (|| {
        let owner = sid_text(owner).ok_or("cannot read the folder's owner")?;
        if dacl.is_null() {
            return Ok(Security {
                owner,
                entries: None,
            });
        }
        let mut info = ACL_SIZE_INFORMATION {
            AceCount: 0,
            AclBytesInUse: 0,
            AclBytesFree: 0,
        };
        // SAFETY: `dacl` is a valid ACL inside `descriptor`.
        let ok = unsafe {
            GetAclInformation(
                dacl,
                (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        if ok == 0 {
            return Err("cannot read the folder's access list".to_owned());
        }
        let mut entries = Vec::with_capacity(info.AceCount as usize);
        for index in 0..info.AceCount {
            let mut ace: *mut std::ffi::c_void = std::ptr::null_mut();
            // SAFETY: `index` is below the ACL's count.
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                return Err("cannot read the folder's access list".to_owned());
            }
            // SAFETY: every ACE starts with an ACE_HEADER.
            let header = unsafe { *ace.cast::<ACE_HEADER>() };
            if header.AceType != ACCESS_ALLOWED {
                // Deny entries only take rights away; any other allow kind (object, callback)
                // is refused by `judge` without reading its body.
                entries.push(Entry {
                    kind: header.AceType,
                    flags: header.AceFlags,
                    mask: 0,
                    sid: String::new(),
                });
                continue;
            }
            let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
            // SAFETY: an ACCESS_ALLOWED_ACE: the SID starts at SidStart.
            let (mask, sid) = unsafe {
                (
                    (*allowed).Mask,
                    std::ptr::addr_of_mut!((*allowed).SidStart).cast(),
                )
            };
            entries.push(Entry {
                kind: header.AceType,
                flags: header.AceFlags,
                mask,
                sid: sid_text(sid).ok_or("cannot read the folder's access list")?,
            });
        }
        Ok(Security {
            owner,
            entries: Some(entries),
        })
    })();
    // SAFETY: allocated by GetNamedSecurityInfoW.
    unsafe { LocalFree(descriptor.cast()) };
    result.map(|security| (user, security))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "S-1-5-21-1111111111-2222222222-3333333333-1001";
    const SOMEONE: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";
    const USERS: &str = "S-1-5-32-545";
    const AUTHENTICATED: &str = "S-1-5-11";
    const EVERYONE: &str = "S-1-1-0";
    /// `FILE_ALL_ACCESS`.
    const FULL: u32 = 0x001F_01FF;
    /// `FILE_GENERIC_READ | FILE_GENERIC_EXECUTE`.
    const READ_EXECUTE: u32 = 0x0012_00A9;

    fn allow(sid: &str, mask: u32) -> Entry {
        Entry {
            kind: ACCESS_ALLOWED,
            flags: 0,
            mask,
            sid: sid.into(),
        }
    }

    /// What a folder under `%LOCALAPPDATA%` inherits from the profile: the user, SYSTEM and
    /// Administrators, all full control.
    fn profile_folder() -> Security {
        Security {
            owner: ME.into(),
            entries: Some(vec![
                allow(LOCAL_SYSTEM, FULL),
                allow(ADMINISTRATORS, FULL),
                allow(ME, FULL),
            ]),
        }
    }

    #[test]
    fn a_folder_in_the_users_profile_is_theirs() {
        assert_eq!(judge("C:\\x", ME, &profile_folder()), Ok(()));
        // SIDs compare without regard to case (`s-1-…` is the same SID).
        assert_eq!(
            judge("C:\\x", &ME.to_ascii_lowercase(), &profile_folder()),
            Ok(())
        );
        // Others may read and run: that doesn't let them plant a file.
        let mut readable = profile_folder();
        readable
            .entries
            .as_mut()
            .unwrap()
            .extend([allow(USERS, READ_EXECUTE), allow(EVERYONE, READ_EXECUTE)]);
        assert_eq!(judge("C:\\x", ME, &readable), Ok(()));
    }

    #[test]
    fn another_owner_is_refused() {
        let mut theirs = profile_folder();
        theirs.owner = SOMEONE.into();
        let error = judge("C:\\x", ME, &theirs).unwrap_err();
        assert!(error.contains("belongs to another user"), "{error}");
        // Even Administrators as owner: an elevated install isn't this user's.
        theirs.owner = ADMINISTRATORS.into();
        assert!(judge("C:\\x", ME, &theirs).is_err());
    }

    #[test]
    fn a_folder_others_can_write_is_refused() {
        // `C:\Temp`-like: Authenticated Users may add files; `C:\ProgramData`-like: Users may.
        for (sid, mask) in [
            (AUTHENTICATED, 0x0013_01BF), // FILE_GENERIC_MODIFY-ish
            (USERS, 0x0000_0002),         // FILE_ADD_FILE
            (USERS, 0x0000_0004),         // FILE_ADD_SUBDIRECTORY
            (EVERYONE, 0x1000_0000),      // GENERIC_ALL
            (EVERYONE, 0x4000_0000),      // GENERIC_WRITE
            (SOMEONE, 0x0004_0000),       // WRITE_DAC
            (SOMEONE, 0x0008_0000),       // WRITE_OWNER
            (SOMEONE, 0x0001_0000),       // DELETE
            (SOMEONE, 0x0000_0040),       // FILE_DELETE_CHILD
        ] {
            let mut shared = profile_folder();
            shared.entries.as_mut().unwrap().push(allow(sid, mask));
            let error = judge("C:\\x", ME, &shared).unwrap_err();
            assert!(error.contains("other users"), "{sid} {mask:#x}: {error}");
            assert!(error.contains(sid), "{error}");
        }
    }

    #[test]
    fn inherit_only_and_deny_entries_do_not_count() {
        let mut folder = profile_folder();
        folder.entries.as_mut().unwrap().extend([
            Entry {
                kind: ACCESS_ALLOWED,
                flags: INHERIT_ONLY | 0x01 | 0x02,
                mask: FULL,
                sid: USERS.into(),
            },
            Entry {
                kind: 1, // ACCESS_DENIED_ACE_TYPE
                flags: 0,
                mask: FULL,
                sid: EVERYONE.into(),
            },
            allow(CREATOR_OWNER, FULL),
            allow(OWNER_RIGHTS, FULL),
        ]);
        assert_eq!(judge("C:\\x", ME, &folder), Ok(()));
        // A callback allow entry isn't read, so the folder is refused.
        folder.entries.as_mut().unwrap().push(Entry {
            kind: 9,
            flags: 0,
            mask: 0,
            sid: String::new(),
        });
        assert!(judge("C:\\x", ME, &folder).is_err());
    }

    #[test]
    fn no_access_list_is_refused() {
        let open = Security {
            owner: ME.into(),
            entries: None,
        };
        assert!(
            judge("C:\\x", ME, &open)
                .unwrap_err()
                .contains("no access list")
        );
        // An empty list grants nobody anything: private.
        let empty = Security {
            owner: ME.into(),
            entries: Some(Vec::new()),
        };
        assert_eq!(judge("C:\\x", ME, &empty), Ok(()));
    }

    /// Windows only (the `windows-link` CI job): the real owner and access list, read with
    /// `GetNamedSecurityInfoW`, through `check_private_dir` as the updater calls it.
    #[cfg(windows)]
    #[test]
    fn windows_only_a_new_local_app_data_folder_is_private_and_shared_ones_are_not() {
        use crate::update::check_private_dir;
        let local = std::env::var_os("LOCALAPPDATA").expect("LOCALAPPDATA");
        let dir =
            std::path::Path::new(&local).join(format!("semaphore-acl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let result = check_private_dir(&dir);
        // Canonical (`\\?\C:\...`), as the install detection passes it.
        let canonical = std::fs::canonicalize(&dir).unwrap();
        let canonical_result = check_private_dir(&canonical);
        let (user, security) = read(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(result, Ok(()), "{security:?}");
        assert_eq!(canonical_result, Ok(()));
        assert!(user.starts_with("S-1-5-"), "{user}");
        assert!(security.owner.eq_ignore_ascii_case(&user));
        for shared in [r"C:\ProgramData", r"C:\Windows\Temp"] {
            let refused = check_private_dir(std::path::Path::new(shared));
            assert!(refused.is_err(), "{shared}: {refused:?}");
        }
    }
    /// Windows only: the OpenH264 download's folder, `<data dir>\codecs\openh264`, made fresh under
    /// the roaming `%APPDATA%` (where the app's data directory is) by `prepare_private_dir`, as
    /// `semaphore-app`'s `openh264` module does, passes `check_private_dir`.
    #[cfg(windows)]
    #[test]
    fn windows_only_a_new_codecs_folder_under_app_data_is_private() {
        use crate::update::prepare_private_dir;
        let roaming = std::env::var_os("APPDATA").expect("APPDATA");
        let root = std::path::Path::new(&roaming)
            .join(format!("semaphore-codecs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("data").join("codecs").join("openh264");
        let result = prepare_private_dir(&dir);
        let security = read(&dir);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(result, Ok(()), "{security:?}");
    }
}
