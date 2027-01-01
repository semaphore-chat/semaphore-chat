//! A request with a password in it can be printed without showing it.

use semaphore_wire::types::{CreateEeListDto, CreateEeListDtoPassword};

#[test]
fn a_printed_request_leaves_the_password_out() {
    let password: CreateEeListDtoPassword = "correct horse".parse().unwrap();
    let body = CreateEeListDto {
        entries: "AAAA".parse().unwrap(),
        password: Some(password),
        oidc_flow: None,
        proof_nonce: None,
    };
    let printed = format!("{body:?} {body:#?}");
    assert!(printed.contains("CreateEeListDtoPassword(..)"), "{printed}");
    assert!(!printed.contains("horse"), "{printed}");
}
