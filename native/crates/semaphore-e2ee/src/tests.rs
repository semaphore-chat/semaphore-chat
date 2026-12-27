use crate::label;
use crate::{
    DeviceId, Hash, KeyError, SendingKey, SignatureError, SigningKey, check_seal_key,
    check_sign_key, device_id, verify,
};

fn unhex(text: &str) -> [u8; 32] {
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap();
    }
    out
}

const REFUSED_SIGN: [&str; 10] = [
    "0100000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000080",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000080",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
];

const REFUSED_SEAL: [&str; 5] = [
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000000",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800",
    "5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157",
];

const FIELD_PRIME: &str = "edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f";
const GROUP_ORDER: &str = "edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010";

#[test]
fn fixed_examples_of_2_11() {
    let sign = crate::SignKey::new([0x11; 32]).unwrap();
    assert_eq!(
        device_id(&sign),
        DeviceId([
            0xc3, 0xa5, 0xbe, 0xa3, 0x44, 0x61, 0x0f, 0x75, 0x2a, 0x91, 0x1c, 0x73, 0xbc, 0x9e,
            0xb9, 0xe3
        ])
    );
    let sending = SendingKey::new(&[0x22; 32]);
    assert_eq!(
        sending.key_id(),
        Hash(unhex(
            "8c35105be125fe1f8f3acf86a9ea2df9b7a2e5e65be66dd45d1150ad863c9d8e"
        ))
    );
}

#[test]
fn sign_keys_are_checked() {
    assert_eq!(check_sign_key(&[0x11; 32]), Ok(()));
    // The top bit is the sign bit; the lower 255 bits are what must be below p.
    let mut top = [0x11; 32];
    top[31] |= 0x80;
    assert_eq!(check_sign_key(&top), Ok(()));
    // p itself and values above it are refused.
    assert_eq!(
        check_sign_key(&unhex(FIELD_PRIME)),
        Err(KeyError::SignKeyRange)
    );
    assert_eq!(check_sign_key(&[0xff; 32]), Err(KeyError::SignKeyRange));
    for key in REFUSED_SIGN {
        assert_eq!(
            check_sign_key(&unhex(key)),
            Err(KeyError::SignKeyRefused),
            "{key}"
        );
    }
}

#[test]
fn seal_keys_are_checked() {
    assert_eq!(check_seal_key(&[0x11; 32]), Ok(()));
    let mut top = [0x11; 32];
    top[31] |= 0x80;
    assert_eq!(check_seal_key(&top), Err(KeyError::SealKeyTopBit));
    assert_eq!(
        check_seal_key(&unhex(FIELD_PRIME)),
        Err(KeyError::SealKeyRange)
    );
    let mut over = [0xff; 32];
    over[31] = 0x7f;
    assert_eq!(check_seal_key(&over), Err(KeyError::SealKeyRange));
    for key in REFUSED_SEAL {
        assert_eq!(
            check_seal_key(&unhex(key)),
            Err(KeyError::SealKeyRefused),
            "{key}"
        );
    }
}

fn signed_fixture() -> ([u8; 32], [u8; 64]) {
    let key = SigningKey::from_seed(&[7; 32]);
    let public = key.public();
    let signature = key.sign_labeled(label::ENTRY, b"message");
    (*public.as_bytes(), signature)
}

#[test]
fn signature_check_step_1_refuses_the_key() {
    let (_, signature) = signed_fixture();
    let mut refused_key_sig = signature;
    refused_key_sig[..32].copy_from_slice(&[0; 32]);
    assert_eq!(
        verify(
            &unhex(REFUSED_SIGN[0]),
            label::ENTRY,
            b"message",
            &refused_key_sig
        ),
        Err(SignatureError::Key(KeyError::SignKeyRefused))
    );
    // The key check comes first.
    assert_eq!(
        verify(&[0xff; 32], label::ENTRY, b"message", &refused_key_sig),
        Err(SignatureError::Key(KeyError::SignKeyRange))
    );
}

#[test]
fn signature_check_step_2_refuses_the_first_half() {
    let (key, signature) = signed_fixture();
    let mut bad = signature;
    bad[..32].copy_from_slice(&[0; 32]);
    assert_eq!(
        verify(&key, label::ENTRY, b"message", &bad),
        Err(SignatureError::FirstHalf(KeyError::SignKeyRefused))
    );
    // The first half is checked before the last half.
    bad[32..].copy_from_slice(&[0xff; 32]);
    assert_eq!(
        verify(&key, label::ENTRY, b"message", &bad),
        Err(SignatureError::FirstHalf(KeyError::SignKeyRefused))
    );
}

#[test]
fn signature_check_step_3_refuses_the_last_half() {
    let (key, signature) = signed_fixture();
    for scalar in [unhex(GROUP_ORDER), [0xff; 32]] {
        let mut bad = signature;
        bad[32..].copy_from_slice(&scalar);
        assert_eq!(
            verify(&key, label::ENTRY, b"message", &bad),
            Err(SignatureError::LastHalf)
        );
    }
    let mut below = unhex(GROUP_ORDER);
    below[0] -= 1;
    let mut ok = signature;
    ok[32..].copy_from_slice(&below);
    assert_eq!(
        verify(&key, label::ENTRY, b"message", &ok),
        Err(SignatureError::Verify)
    );
}

#[test]
fn signature_check_step_4_verifies() {
    let (key, signature) = signed_fixture();
    assert_eq!(verify(&key, label::ENTRY, b"message", &signature), Ok(()));
    assert_eq!(
        verify(&key, label::ENTRY, b"other", &signature),
        Err(SignatureError::Verify)
    );
    assert_eq!(
        verify(&key, label::JOIN, b"message", &signature),
        Err(SignatureError::Verify)
    );
}

#[test]
fn secret_keys_hide_and_wipe() {
    let key = SigningKey::from_seed(&[9; 32]);
    let sending = SendingKey::new(&[9; 32]);
    assert_eq!(format!("{key:?}"), "SigningKey(..)");
    assert_eq!(format!("{sending:?}"), "SendingKey(..)");
    assert_eq!(key.seed().as_ref(), &[9; 32]);
}
