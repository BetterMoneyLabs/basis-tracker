// Manual test runner functions

use crate::{blake2b256_hash, schnorr_tests, IouNote, NoteKey};

pub fn run_all_tests() -> Result<(), String> {
    println!("Running Basis Store tests...");

    test_iou_note_creation()?;
    test_signing_message()?;
    test_note_key_generation()?;
    test_signature_verification()?;
    test_simple_hash_consistency()?;
    test_roundtrip_signature()?;
    test_signature_tampering()?;
    test_multiple_signatures()?;
    test_timestamp_validation_future_timestamp()?;
    test_timestamp_validation_increasing_timestamps()?;
    test_timestamp_validation_non_increasing_timestamps()?;
    test_different_issuer_recipient_pairs_allow_same_timestamps()?;
    schnorr_tests::run_schnorr_test_vectors()?;

    println!("All tests passed!");
    Ok(())
}

fn test_iou_note_creation() -> Result<(), String> {
    let recipient_pubkey = [1u8; 33];
    let signature = [2u8; 65];

    let note = IouNote::new(
        recipient_pubkey,
        1000,
        0,
        1234567890,
        signature,
        [0x42; 32],
        crate::DenomKey::Erg,
    );

    if note.recipient_pubkey != recipient_pubkey {
        return Err("recipient_pubkey mismatch".to_string());
    }
    if note.amount_collected != 1000 {
        return Err("amount_collected mismatch".to_string());
    }
    if note.amount_redeemed != 0 {
        return Err("amount_redeemed mismatch".to_string());
    }
    if note.timestamp != 1234567890 {
        return Err("timestamp mismatch".to_string());
    }
    if note.signature != signature {
        return Err("signature mismatch".to_string());
    }

    println!("✓ test_iou_note_creation passed");
    Ok(())
}

fn test_signing_message() -> Result<(), String> {
    let owner_pubkey = [1u8; 33];
    let receiver_pubkey = [2u8; 33];
    let timestamp = 1743379200000u64;
    let note = IouNote::new(
        receiver_pubkey,
        1000,
        0,
        timestamp,
        [3u8; 65],
        [0x42; 32],
        crate::DenomKey::Erg,
    );

    // Format: key (32) || totalDebt (8) || timestamp (8) || trackerNftId (32) = 80 bytes
    let message = note.signing_message(&owner_pubkey);
    if message.is_empty() {
        return Err("signing message is empty".to_string());
    }

    if message.len() != 80 {
        return Err(format!(
            "signing message should be 80 bytes, got {}",
            message.len()
        ));
    }

    println!("✓ test_signing_message passed");
    Ok(())
}

fn test_note_key_generation() -> Result<(), String> {
    let issuer_pubkey = [1u8; 33];
    let recipient_pubkey = [2u8; 33];

    let note_key = NoteKey::from_keys(&issuer_pubkey, &recipient_pubkey);
    let note_key_reverse = NoteKey::from_keys(&recipient_pubkey, &issuer_pubkey);

    if note_key.key_hash == note_key_reverse.key_hash {
        return Err("issuer+recipient and recipient+issuer hashes should be different".to_string());
    }

    let note_key2 = NoteKey::from_keys(&issuer_pubkey, &recipient_pubkey);
    if note_key.key_hash != note_key2.key_hash {
        return Err("key hash should be consistent for same inputs".to_string());
    }

    println!("✓ test_note_key_generation passed");
    Ok(())
}

fn test_signature_verification() -> Result<(), String> {
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();

    // Generate a test key pair
    let secret_key = SecretKey::from_slice(&[1u8; 32]).unwrap();
    let public_key = secp256k1::PublicKey::from_secret_key(&secp, &secret_key);
    let issuer_pubkey = public_key.serialize();

    // Create a test note
    let recipient_pubkey = [2u8; 33];
    let amount = 1000u64;
    let timestamp = 1234567890u64;

    // Create a valid signature using our implementation
    let note = IouNote::create_and_sign(
        recipient_pubkey,
        amount,
        timestamp,
        &[1u8; 32],
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .expect("Failed to create valid signature");

    // Test valid signature (basic format validation)
    if note.verify_signature(&issuer_pubkey).is_err() {
        return Err("should pass with valid signature format".to_string());
    }

    // Test invalid signature (all zeros)
    let invalid_note = IouNote::new(
        recipient_pubkey,
        amount,
        0,
        timestamp,
        [0u8; 65],
        [0x42; 32],
        crate::DenomKey::Erg,
    );

    if invalid_note.verify_signature(&issuer_pubkey).is_ok() {
        return Err("should fail with zero signature".to_string());
    }

    println!("✓ test_signature_verification passed");
    Ok(())
}

fn test_simple_hash_consistency() -> Result<(), String> {
    let data1 = [1u8; 33];
    let data2 = [2u8; 33];

    let hash1 = blake2b256_hash(&data1);
    let hash2 = blake2b256_hash(&data1);
    if hash1 != hash2 {
        return Err("same input should produce same hash".to_string());
    }

    let hash3 = blake2b256_hash(&data2);
    if hash1 == hash3 {
        return Err("different input should produce different hash".to_string());
    }

    println!("✓ test_simple_hash_consistency passed");
    Ok(())
}

fn test_roundtrip_signature() -> Result<(), String> {
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();

    // Generate test key pair
    let secret_key = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let public_key = secp256k1::PublicKey::from_secret_key(&secp, &secret_key);
    let issuer_pubkey = public_key.serialize();

    // Test data
    let recipient_pubkey = [2u8; 33];
    let amount = 1000u64;
    let timestamp = 1234567890u64;

    // Create and sign a note
    let note = IouNote::create_and_sign(
        recipient_pubkey,
        amount,
        timestamp,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;

    // Verify the signature
    println!("Testing signature verification...");
    println!("Signature: {:?}", note.signature);
    println!("Issuer pubkey: {:?}", issuer_pubkey);

    note.verify_signature(&issuer_pubkey)
        .map_err(|e| format!("Signature verification failed: {:?}", e))?;

    // Verify note data is correct
    if note.recipient_pubkey != recipient_pubkey {
        return Err("recipient_pubkey mismatch".to_string());
    }
    if note.amount_collected != amount {
        return Err("amount_collected mismatch".to_string());
    }
    if note.timestamp != timestamp {
        return Err("timestamp mismatch".to_string());
    }

    println!("✓ test_roundtrip_signature passed");
    Ok(())
}

fn test_signature_tampering() -> Result<(), String> {
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();

    // Generate test key pair
    let secret_key = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let public_key = secp256k1::PublicKey::from_secret_key(&secp, &secret_key);
    let issuer_pubkey = public_key.serialize();

    // Create and sign a valid note
    let mut note = IouNote::create_and_sign(
        [2u8; 33],
        1000,
        1234567890,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;

    // Test 1: Tamper with signature
    note.signature[0] ^= 0x01; // Flip a bit in the signature
    if note.verify_signature(&issuer_pubkey).is_ok() {
        return Err("Tampered signature should fail verification".to_string());
    }

    // Test 2: Tamper with recipient
    let mut note2 = IouNote::create_and_sign(
        [2u8; 33],
        1000,
        1234567890,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;
    note2.recipient_pubkey[0] ^= 0x01;
    if note2.verify_signature(&issuer_pubkey).is_ok() {
        return Err("Tampered recipient should fail verification".to_string());
    }

    // Test 3: Tamper with amount
    let mut note3 = IouNote::create_and_sign(
        [2u8; 33],
        1000,
        1234567890,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;
    note3.amount_collected = 2000;
    if note3.verify_signature(&issuer_pubkey).is_ok() {
        return Err("Tampered amount should fail verification".to_string());
    }

    // Test 4: Wrong issuer public key
    let wrong_pubkey = [0u8; 33];
    let note4 = IouNote::create_and_sign(
        [2u8; 33],
        1000,
        1234567890,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;
    if note4.verify_signature(&wrong_pubkey).is_ok() {
        return Err("Wrong issuer pubkey should fail verification".to_string());
    }

    println!("✓ test_signature_tampering passed");
    Ok(())
}

fn test_multiple_signatures() -> Result<(), String> {
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();

    // Generate multiple key pairs
    let secret_key1 = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let public_key1 = secp256k1::PublicKey::from_secret_key(&secp, &secret_key1);
    let issuer_pubkey1 = public_key1.serialize();

    let secret_key2 = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let public_key2 = secp256k1::PublicKey::from_secret_key(&secp, &secret_key2);
    let issuer_pubkey2 = public_key2.serialize();

    // Create notes with different issuers
    let note1 = IouNote::create_and_sign(
        [2u8; 33],
        1000,
        1234567890,
        &secret_key1.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;

    let note2 = IouNote::create_and_sign(
        [2u8; 33],
        2000,
        1234567891,
        &secret_key2.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create and sign note: {:?}", e))?;

    // Verify each note with its correct issuer
    note1
        .verify_signature(&issuer_pubkey1)
        .map_err(|e| format!("Note1 verification failed: {:?}", e))?;

    note2
        .verify_signature(&issuer_pubkey2)
        .map_err(|e| format!("Note2 verification failed: {:?}", e))?;

    // Verify that notes fail with wrong issuers
    if note1.verify_signature(&issuer_pubkey2).is_ok() {
        return Err("Note1 should fail with issuer2 pubkey".to_string());
    }

    if note2.verify_signature(&issuer_pubkey1).is_ok() {
        return Err("Note2 should fail with issuer1 pubkey".to_string());
    }

    println!("✓ test_multiple_signatures passed");
    Ok(())
}

fn test_timestamp_validation_future_timestamp() -> Result<(), String> {
    use crate::{IouNote, PubKey, TrackerStateManager};

    let mut tracker = TrackerStateManager::new_with_temp_storage();
    let issuer_pubkey: PubKey = [1u8; 33];
    let recipient_pubkey: PubKey = [2u8; 33];

    // Create a note with a far future timestamp (in milliseconds)
    let note = IouNote::new(
        recipient_pubkey,
        1000,
        0,
        9999999999999, // Far future timestamp in milliseconds
        [0u8; 65],
        [0x42; 32],
        crate::DenomKey::Erg,
    );

    // Should fail with FutureTimestamp error
    let result = tracker.add_note(&issuer_pubkey, &note);
    match result {
        Err(crate::NoteError::FutureTimestamp) => Ok(()),
        _ => Err("Expected FutureTimestamp error".to_string()),
    }
}

fn test_timestamp_validation_increasing_timestamps() -> Result<(), String> {
    use crate::{IouNote, PubKey, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();
    let secret_key = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let issuer_pubkey_bytes = secp256k1::PublicKey::from_secret_key(&secp, &secret_key).serialize();

    let mut tracker = TrackerStateManager::new_with_temp_storage();
    let recipient_pubkey: PubKey = [2u8; 33];

    // Create first signed note
    let note1 = IouNote::create_and_sign(
        recipient_pubkey,
        1000,
        1000000,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create first note: {:?}", e))?;

    let result1 = tracker.add_note(&issuer_pubkey_bytes, &note1);
    if result1.is_err() {
        return Err(format!("First note should succeed: {:?}", result1.err()));
    }

    // Create second signed note with higher timestamp
    let note2 = IouNote::create_and_sign(
        recipient_pubkey,
        2000,
        1000001,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create second note: {:?}", e))?;

    let result2 = tracker.add_note(&issuer_pubkey_bytes, &note2);
    if result2.is_err() {
        return Err(format!(
            "Second note with higher timestamp should succeed: {:?}",
            result2.err()
        ));
    }

    Ok(())
}

fn test_timestamp_validation_non_increasing_timestamps() -> Result<(), String> {
    use crate::{IouNote, PubKey, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();
    let secret_key = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let issuer_pubkey_bytes = secp256k1::PublicKey::from_secret_key(&secp, &secret_key).serialize();

    let mut tracker = TrackerStateManager::new_with_temp_storage();
    let recipient_pubkey: PubKey = [2u8; 33];

    // Add first signed note
    let note1 = IouNote::create_and_sign(
        recipient_pubkey,
        1000,
        1000000,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create first note: {:?}", e))?;

    let result1 = tracker.add_note(&issuer_pubkey_bytes, &note1);
    if result1.is_err() {
        return Err(format!("First note should succeed: {:?}", result1.err()));
    }

    // Try to add note with same timestamp - should fail
    let note2 = IouNote::create_and_sign(
        recipient_pubkey,
        2000,
        1000000,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create second note: {:?}", e))?;

    let result2 = tracker.add_note(&issuer_pubkey_bytes, &note2);
    match result2 {
        Err(crate::NoteError::PastTimestamp) => {} // Expected
        _ => {
            return Err(format!(
                "Expected PastTimestamp error for same timestamp, got: {:?}",
                result2.err()
            ))
        }
    }

    // Try to add note with lower timestamp - should fail
    let note3 = IouNote::create_and_sign(
        recipient_pubkey,
        2000,
        999999,
        &secret_key.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create third note: {:?}", e))?;

    let result3 = tracker.add_note(&issuer_pubkey_bytes, &note3);
    match result3 {
        Err(crate::NoteError::PastTimestamp) => Ok(()), // Expected
        _ => Err(format!(
            "Expected PastTimestamp error for lower timestamp, got: {:?}",
            result3.err()
        )),
    }
}

fn test_different_issuer_recipient_pairs_allow_same_timestamps() -> Result<(), String> {
    use crate::{IouNote, PubKey, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    let secp = Secp256k1::new();
    let secret_key1 = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let secret_key2 = SecretKey::new(&mut secp256k1::rand::thread_rng());
    let issuer1_pubkey = secp256k1::PublicKey::from_secret_key(&secp, &secret_key1).serialize();
    let issuer2_pubkey = secp256k1::PublicKey::from_secret_key(&secp, &secret_key2).serialize();

    let mut tracker = TrackerStateManager::new_with_temp_storage();
    let recipient_pubkey: PubKey = [3u8; 33];

    // Add note for first issuer
    let note1 = IouNote::create_and_sign(
        recipient_pubkey,
        1000,
        1000000,
        &secret_key1.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create first note: {:?}", e))?;

    let result1 = tracker.add_note(&issuer1_pubkey, &note1);
    if result1.is_err() {
        return Err(format!("First note should succeed: {:?}", result1.err()));
    }

    // Add note for different issuer with same timestamp - should succeed
    let note2 = IouNote::create_and_sign(
        recipient_pubkey,
        1000,
        1000000,
        &secret_key2.secret_bytes(),
        &[0x42; 32],
        crate::DenomKey::Erg,
    )
    .map_err(|e| format!("Failed to create second note: {:?}", e))?;

    let result2 = tracker.add_note(&issuer2_pubkey, &note2);
    if result2.is_err() {
        return Err("Note with same timestamp but different issuer should succeed".to_string());
    }

    Ok(())
}

#[cfg(test)]
mod test_module {
    use crate::schnorr_tests;

    #[test]
    fn test_iou_note_creation() {
        super::test_iou_note_creation().unwrap();
    }

    #[test]
    fn test_signing_message() {
        super::test_signing_message().unwrap();
    }

    #[test]
    fn test_note_key_generation() {
        super::test_note_key_generation().unwrap();
    }

    #[test]
    fn test_signature_verification() {
        super::test_signature_verification().unwrap();
    }

    #[test]
    fn test_simple_hash_consistency() {
        super::test_simple_hash_consistency().unwrap();
    }

    #[test]
    fn test_schnorr_test_vectors() {
        schnorr_tests::run_schnorr_test_vectors().unwrap();
    }

    #[test]
    fn test_roundtrip_signature() {
        super::test_roundtrip_signature().unwrap();
    }

    #[test]
    fn test_signature_tampering() {
        super::test_signature_tampering().unwrap();
    }

    #[test]
    fn test_multiple_signatures() {
        super::test_multiple_signatures().unwrap();
    }

    #[test]
    fn test_timestamp_validation_future_timestamp() {
        super::test_timestamp_validation_future_timestamp().unwrap();
    }

    #[test]
    fn test_timestamp_validation_increasing_timestamps() {
        super::test_timestamp_validation_increasing_timestamps().unwrap();
    }

    #[test]
    fn test_timestamp_validation_non_increasing_timestamps() {
        super::test_timestamp_validation_non_increasing_timestamps().unwrap();
    }

    #[test]
    fn test_different_issuer_recipient_pairs_allow_same_timestamps() {
        super::test_different_issuer_recipient_pairs_allow_same_timestamps().unwrap();
    }
}

#[cfg(test)]
mod confirmation_state_tests {
    use crate::{IouNote, NoteConfirmationStatus, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    fn make_manager() -> TrackerStateManager {
        TrackerStateManager::new_with_temp_storage()
    }

    fn issuer_pubkey(secret_key: &[u8; 32]) -> [u8; 33] {
        let secp = Secp256k1::new();
        let sk = SecretKey::from_slice(secret_key).expect("valid secret key");
        secp256k1::PublicKey::from_secret_key(&secp, &sk).serialize()
    }

    fn create_note(
        issuer_secret: &[u8; 32],
        recipient: &[u8; 33],
        amount: u64,
        timestamp: u64,
    ) -> IouNote {
        IouNote::create_and_sign(
            *recipient,
            amount,
            timestamp,
            issuer_secret,
            &[0x42; 32],
            crate::DenomKey::Erg,
        )
        .unwrap()
    }

    #[test]
    fn fresh_note_is_local_only() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::LocalOnly);
        assert_eq!(confirmation.confirmed_total_debt, None);
        assert_eq!(confirmation.pending_total_debt, None);
    }

    #[test]
    fn mark_notes_pending_transitions_to_pending() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();

        let digest = manager.get_state().avl_root_digest;
        let count = manager.mark_notes_pending(digest, "tx123", 100).unwrap();
        assert_eq!(count, 1);

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::Pending);
        assert_eq!(confirmation.pending_total_debt, Some(1000));
        assert_eq!(confirmation.pending_tx_id, Some("tx123".to_string()));
    }

    #[test]
    fn confirm_pending_notes_promotes_to_confirmed() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx123", 100).unwrap();
        manager
            .confirm_pending_notes(digest, "box123", 200)
            .unwrap();

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::Confirmed);
        assert_eq!(confirmation.confirmed_total_debt, Some(1000));
        assert_eq!(confirmation.confirmed_box_id, Some("box123".to_string()));
        assert_eq!(confirmation.confirmed_height, Some(200));
        assert_eq!(confirmation.pending_total_debt, None);
        assert_eq!(confirmation.pending_tx_id, None);
    }

    #[test]
    fn revert_pending_notes_returns_to_local_only() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx123", 100).unwrap();
        manager.revert_pending_notes().unwrap();

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::LocalOnly);
        assert_eq!(confirmation.confirmed_total_debt, None);
        assert_eq!(confirmation.pending_total_debt, None);
        assert_eq!(confirmation.pending_tx_id, None);
    }

    #[test]
    fn reconcile_matching_digest_confirms_all_notes() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();
        let digest = manager.get_state().avl_root_digest;
        let count = manager
            .reconcile_with_confirmed_digest(&digest, "box456", 300)
            .unwrap();
        assert_eq!(count, 1);

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::Confirmed);
        assert_eq!(confirmation.confirmed_total_debt, Some(1000));
        assert_eq!(confirmation.confirmed_box_id, Some("box456".to_string()));
        assert_eq!(confirmation.confirmed_height, Some(300));
    }

    #[test]
    fn non_matching_digest_does_not_confirm() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();
        let other_digest = [0u8; 33];
        let count = manager
            .reconcile_with_confirmed_digest(&other_digest, "box789", 300)
            .unwrap();
        assert_eq!(count, 0);

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::LocalOnly);
    }

    #[test]
    fn rebuild_confirmations_clears_pending_state() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx123", 100).unwrap();

        manager.rebuild_confirmations();

        let confirmation = manager
            .get_confirmation(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(confirmation.status, NoteConfirmationStatus::LocalOnly);
        assert_eq!(confirmation.pending_total_debt, None);
        assert_eq!(confirmation.pending_tx_id, None);
    }

    #[test]
    fn note_confirmation_redeemable_amount() {
        let confirmation = crate::NoteConfirmation {
            status: NoteConfirmationStatus::Confirmed,
            confirmed_total_debt: Some(1000),
            pending_total_debt: None,
            confirmed_box_id: None,
            confirmed_height: None,
            pending_tx_id: None,
        };

        assert!(confirmation.is_redeemable(0));
        assert_eq!(confirmation.redeemable_amount(0), 1000);
        assert!(confirmation.is_redeemable(500));
        assert_eq!(confirmation.redeemable_amount(500), 500);
        assert!(!confirmation.is_redeemable(1000));
        assert_eq!(confirmation.redeemable_amount(1000), 0);
        assert!(!confirmation.is_redeemable(1500));
        assert_eq!(confirmation.redeemable_amount(1500), 0);
    }

    #[test]
    fn committed_proof_rejects_unconfirmed_note() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];
        let note = create_note(&issuer_secret, &recipient, 1000, 1);

        manager.add_note(&issuer, &note).unwrap();

        let result = manager.generate_committed_tracker_lookup_proof(
            &issuer,
            &recipient,
            &crate::DenomKey::Erg,
        );
        assert!(
            matches!(result, Err(crate::NoteError::NoteNotConfirmed)),
            "expected NoteNotConfirmed, got {:?}",
            result
        );
    }

    /// Issue #15 S6: redemption proofs must be generated against the committed
    /// on-chain state. A note posted after the last commitment changes the live
    /// tree digest but must not affect committed proofs for already-confirmed
    /// notes, and must itself be rejected until confirmed.
    #[test]
    fn committed_proof_unaffected_by_later_unconfirmed_notes() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient1 = [2u8; 33];
        let recipient2 = [3u8; 33];

        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient1, 1000, 1))
            .unwrap();
        let digest1 = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest1, "tx1", 100).unwrap();
        manager.confirm_pending_notes(digest1, "box1", 200).unwrap();
        assert_eq!(manager.confirmed_digest(), Some(digest1));

        // Committed proof for the confirmed note works and carries the confirmed value.
        let proof1 = manager
            .generate_committed_tracker_lookup_proof(&issuer, &recipient1, &crate::DenomKey::Erg)
            .expect("committed proof for confirmed note");
        assert_eq!(proof1.value, 1000u64.to_be_bytes().to_vec());

        // A second note (possibly a self-note from an attacker) changes the live tree.
        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient2, 5000, 2))
            .unwrap();
        assert_ne!(manager.get_state().avl_root_digest, digest1);

        // The committed proof for the first note still verifies against the
        // confirmed digest — redemption liveness is preserved.
        let proof1_after = manager
            .generate_committed_tracker_lookup_proof(&issuer, &recipient1, &crate::DenomKey::Erg)
            .expect("committed proof must survive later unconfirmed notes");
        assert_eq!(proof1_after.value, 1000u64.to_be_bytes().to_vec());
        assert!(
            basis_trees::BasisAvlTree::verify_proof(
                &digest1,
                &proof1_after.proof,
                &proof1_after.key,
                &proof1_after.value,
            ),
            "committed proof must verify against the confirmed on-chain digest"
        );

        // The unconfirmed note itself cannot be redeemed yet.
        let result = manager.generate_committed_tracker_lookup_proof(
            &issuer,
            &recipient2,
            &crate::DenomKey::Erg,
        );
        assert!(
            matches!(result, Err(crate::NoteError::NoteNotConfirmed)),
            "expected NoteNotConfirmed, got {:?}",
            result
        );
    }

    #[test]
    fn committed_proof_errors_when_rebuilt_digest_mismatches() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 1))
            .unwrap();
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 100).unwrap();
        manager.confirm_pending_notes(digest, "box1", 200).unwrap();

        // Reconcile against a digest that does not match the committed tree. The
        // note keeps its confirmed value but the recorded confirmed digest moves,
        // so the rebuilt committed tree no longer reproduces it.
        let other_digest = [9u8; 33];
        manager
            .reconcile_with_confirmed_digest(&other_digest, "box2", 300)
            .unwrap();

        let result = manager.generate_committed_tracker_lookup_proof(
            &issuer,
            &recipient,
            &crate::DenomKey::Erg,
        );
        match result {
            Err(crate::NoteError::StorageError(msg)) => {
                assert!(
                    msg.contains("digest mismatch"),
                    "expected digest mismatch error, got: {}",
                    msg
                );
            }
            other => panic!("expected digest mismatch StorageError, got {:?}", other),
        }
    }
}

#[cfg(test)]
mod debt_monotonicity_tests {
    use crate::{IouNote, NoteError, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    fn make_manager() -> TrackerStateManager {
        TrackerStateManager::new_with_temp_storage()
    }

    fn issuer_pubkey(secret_key: &[u8; 32]) -> [u8; 33] {
        let secp = Secp256k1::new();
        let sk = SecretKey::from_slice(secret_key).expect("valid secret key");
        secp256k1::PublicKey::from_secret_key(&secp, &sk).serialize()
    }

    fn create_note(
        issuer_secret: &[u8; 32],
        recipient: &[u8; 33],
        amount: u64,
        timestamp: u64,
    ) -> IouNote {
        IouNote::create_and_sign(
            *recipient,
            amount,
            timestamp,
            issuer_secret,
            &[0x42; 32],
            crate::DenomKey::Erg,
        )
        .unwrap()
    }

    #[test]
    fn debt_decrease_rejected_on_add_note() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 1))
            .unwrap();

        // A debtor restating a lower cumulative total must be rejected.
        let lower = create_note(&issuer_secret, &recipient, 500, 2);
        let result = manager.add_note(&issuer, &lower);
        assert!(
            matches!(result, Err(NoteError::DebtDecreaseNotPermitted { .. })),
            "expected DebtDecreaseNotPermitted, got {:?}",
            result
        );

        // The stored note keeps the original (higher) total.
        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 1000);
    }

    #[test]
    fn debt_decrease_rejected_on_update_note() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 1))
            .unwrap();

        let lower = create_note(&issuer_secret, &recipient, 0, 2);
        let result = manager.update_note(&issuer, &lower);
        assert!(
            matches!(result, Err(NoteError::DebtDecreaseNotPermitted { .. })),
            "expected DebtDecreaseNotPermitted, got {:?}",
            result
        );

        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 1000);
    }

    #[test]
    fn equal_or_higher_debt_accepted() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 1))
            .unwrap();

        // Equal total (e.g. a re-signed note) is accepted.
        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 2))
            .unwrap();
        // Higher total is accepted.
        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1500, 3))
            .unwrap();
        manager
            .update_note(&issuer, &create_note(&issuer_secret, &recipient, 2000, 4))
            .unwrap();

        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 2000);
    }

    #[test]
    fn amount_redeemed_preserved_across_replacement() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        let mut note = create_note(&issuer_secret, &recipient, 1000, 1);
        note.amount_redeemed = 400;
        manager.add_note(&issuer, &note).unwrap();

        // A replacement note from create_and_sign carries amount_redeemed = 0;
        // the tracked redemption progress must survive the update.
        let replacement = create_note(&issuer_secret, &recipient, 1500, 2);
        assert_eq!(replacement.amount_redeemed, 0);
        manager.add_note(&issuer, &replacement).unwrap();

        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 1500);
        assert_eq!(stored.amount_redeemed, 400);

        // A later redemption (higher amount_redeemed) is recorded via record_redemption;
        // update_note always carries the existing amount_redeemed forward.
        manager
            .record_redemption(&issuer, &recipient, &crate::DenomKey::Erg, 600)
            .unwrap();

        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 1500);
        assert_eq!(stored.amount_redeemed, 600);
    }
}

#[cfg(test)]
mod contract_range_tests {
    use crate::{IouNote, NoteError, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    fn make_manager() -> TrackerStateManager {
        TrackerStateManager::new_with_temp_storage()
    }

    fn issuer_pubkey(secret_key: &[u8; 32]) -> [u8; 33] {
        let secp = Secp256k1::new();
        let sk = SecretKey::from_slice(secret_key).expect("valid secret key");
        secp256k1::PublicKey::from_secret_key(&secp, &sk).serialize()
    }

    fn create_note(
        issuer_secret: &[u8; 32],
        recipient: &[u8; 33],
        amount: u64,
        timestamp: u64,
    ) -> IouNote {
        IouNote::create_and_sign(
            *recipient,
            amount,
            timestamp,
            issuer_secret,
            &[0x42; 32],
            crate::DenomKey::Erg,
        )
        .unwrap()
    }

    #[test]
    fn debt_above_contract_range_rejected_on_add_note() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        // The contract reads totalDebt with the signed byteArrayToLong, so
        // amount_collected >= 2^63 would come out negative on-chain.
        for amount in [u64::MAX, i64::MAX as u64 + 1] {
            let note = create_note(&issuer_secret, &recipient, amount, 1);
            let result = manager.add_note(&issuer, &note);
            assert!(
                matches!(
                    result,
                    Err(NoteError::AmountExceedsContractRange {
                        field: "amount_collected",
                        value,
                    }) if value == amount
                ),
                "expected AmountExceedsContractRange for amount {}, got {:?}",
                amount,
                result
            );
        }

        // The rejected postings must not poison state: a later sane note is accepted.
        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 2))
            .unwrap();
        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 1000);
    }

    #[test]
    fn debt_above_contract_range_rejected_on_update_note() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 1))
            .unwrap();

        for amount in [u64::MAX, i64::MAX as u64 + 1] {
            let note = create_note(&issuer_secret, &recipient, amount, 2);
            let result = manager.update_note(&issuer, &note);
            assert!(
                matches!(
                    result,
                    Err(NoteError::AmountExceedsContractRange {
                        field: "amount_collected",
                        value,
                    }) if value == amount
                ),
                "expected AmountExceedsContractRange for amount {}, got {:?}",
                amount,
                result
            );
        }

        // A later sane note is still accepted.
        manager
            .update_note(&issuer, &create_note(&issuer_secret, &recipient, 2000, 3))
            .unwrap();
        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, 2000);
    }

    #[test]
    fn debt_at_contract_range_max_accepted() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        // i64::MAX exactly still fits the contract's signed long.
        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, i64::MAX as u64, 1),
            )
            .unwrap();
        let stored = manager
            .lookup_note(&issuer, &recipient, &crate::DenomKey::Erg)
            .unwrap();
        assert_eq!(stored.amount_collected, i64::MAX as u64);
    }

    #[test]
    fn timestamp_above_contract_range_rejected() {
        let mut manager = make_manager();
        let issuer_secret = [1u8; 32];
        let issuer = issuer_pubkey(&issuer_secret);
        let recipient = [2u8; 33];

        // u64::MAX is also a future timestamp, but the contract-range check must
        // fire first: FutureTimestamp alone would not explain the on-chain bricking.
        for timestamp in [u64::MAX, i64::MAX as u64 + 1] {
            let note = create_note(&issuer_secret, &recipient, 1000, timestamp);
            let result = manager.add_note(&issuer, &note);
            assert!(
                matches!(
                    result,
                    Err(NoteError::AmountExceedsContractRange {
                        field: "timestamp",
                        value,
                    }) if value == timestamp
                ),
                "expected AmountExceedsContractRange for timestamp {}, got {:?}",
                timestamp,
                result
            );
            let result = manager.update_note(&issuer, &note);
            assert!(
                matches!(
                    result,
                    Err(NoteError::AmountExceedsContractRange {
                        field: "timestamp",
                        value,
                    }) if value == timestamp
                ),
                "expected AmountExceedsContractRange for timestamp {}, got {:?}",
                timestamp,
                result
            );
        }

        // A later sane note is accepted.
        manager
            .add_note(&issuer, &create_note(&issuer_secret, &recipient, 1000, 1))
            .unwrap();
    }
}

/// Multi-denomination acceptance tests for specs/ergo/multi_collateral_reserves.md:
/// independent debt edges per (issuer, recipient, denomination), per-pair reserve
/// trees, and journal-based restart rebuilds reproducing digests exactly.
#[cfg(test)]
mod multi_denomination_tests {
    use crate::{DenomKey, ExchangeAcceptanceView, IouNote, NoteError, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    const NFT: [u8; 32] = [0x42; 32];
    const TOKEN_A: [u8; 32] = [0xa5; 32];
    const TOKEN_B: [u8; 32] = [0xe8; 32];

    fn pubkey(secret_key: &[u8; 32]) -> [u8; 33] {
        let secp = Secp256k1::new();
        let sk = SecretKey::from_slice(secret_key).expect("valid secret key");
        secp256k1::PublicKey::from_secret_key(&secp, &sk).serialize()
    }

    fn create_note(
        issuer_secret: &[u8; 32],
        recipient: &[u8; 33],
        amount: u64,
        timestamp: u64,
        denomination: DenomKey,
    ) -> IouNote {
        IouNote::create_and_sign(
            *recipient,
            amount,
            timestamp,
            issuer_secret,
            &NFT,
            denomination,
        )
        .unwrap()
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// An exchange timestamp for now: the latest one ending in 995 ms (the
    /// exchange residue), inside the validity window.
    fn exchange_ts() -> u64 {
        crate::exchange_timestamp(now_ms())
    }

    /// An ordinary note timestamp for now (never the exchange residue).
    fn ordinary_now_ms() -> u64 {
        crate::ordinary_note_timestamp(now_ms())
    }

    /// Sign an exchange the way the N10 protocol expects: both parties sign the
    /// domain-separated exchange message (pre-totals bound to the current edge
    /// state), and the issuer additionally signs each edge's standard note
    /// message at its new total. Returns (issuer_from, issuer_to,
    /// issuer_exchange, recipient_exchange).
    #[allow(clippy::too_many_arguments)]
    fn exchange_sigs(
        issuer_secret: &[u8; 32],
        recipient_secret: &[u8; 32],
        from_denom: &DenomKey,
        from_pre: u64,
        from_post: u64,
        to_denom: &DenomKey,
        to_pre: u64,
        to_post: u64,
        ts: u64,
    ) -> ([u8; 65], [u8; 65], [u8; 65], [u8; 65]) {
        let issuer = pubkey(issuer_secret);
        let recipient = pubkey(recipient_secret);
        let sign_as = |secret: &[u8; 32], msg: &[u8], pk: &[u8; 33]| {
            crate::schnorr::schnorr_sign(msg, secret, pk).unwrap()
        };
        let msg_from =
            crate::schnorr::signing_message(&issuer, &recipient, from_denom, from_post, ts, &NFT);
        let msg_to =
            crate::schnorr::signing_message(&issuer, &recipient, to_denom, to_post, ts, &NFT);
        let msg_x = crate::schnorr::exchange_signing_message(
            &issuer, &recipient, from_denom, from_pre, from_post, to_denom, to_pre, to_post, ts,
            &NFT,
        );
        (
            sign_as(issuer_secret, &msg_from, &issuer),
            sign_as(issuer_secret, &msg_to, &issuer),
            sign_as(issuer_secret, &msg_x, &issuer),
            sign_as(recipient_secret, &msg_x, &recipient),
        )
    }

    #[test]
    fn same_pair_independent_debt_per_denomination() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer_secret = [1u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&[2u8; 32]);

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    250,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    2500,
                    1002,
                    DenomKey::Token(TOKEN_B),
                ),
            )
            .unwrap();

        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            100
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            250
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_B))
                .unwrap(),
            2500
        );

        // The three edges are distinct tree keys.
        let k_erg = crate::NoteKey::from_assets(&issuer, &recipient, &DenomKey::Erg);
        let k_a = crate::NoteKey::from_assets(&issuer, &recipient, &DenomKey::Token(TOKEN_A));
        let k_b = crate::NoteKey::from_assets(&issuer, &recipient, &DenomKey::Token(TOKEN_B));
        assert_ne!(k_erg, k_a);
        assert_ne!(k_a, k_b);

        // A note signed for one denomination is rejected under another: the
        // denomination is part of the signed message's key.
        let erg_note = create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg);
        let mut wrong = erg_note.clone();
        wrong.denomination = DenomKey::Token(TOKEN_A);
        assert!(matches!(
            wrong.verify_signature(&issuer),
            Err(NoteError::InvalidSignature)
        ));
    }

    #[test]
    fn reserve_trees_are_per_issuer_and_denomination() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer = pubkey(&[1u8; 32]);
        let recipient = pubkey(&[2u8; 32]);

        manager
            .update_already_redeemed(&issuer, &recipient, &DenomKey::Erg, 1000, 10)
            .unwrap();
        manager
            .update_already_redeemed(&issuer, &recipient, &DenomKey::Token(TOKEN_A), 1001, 40)
            .unwrap();

        assert_eq!(
            manager
                .get_already_redeemed(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            10
        );
        assert_eq!(
            manager
                .get_already_redeemed(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            40
        );
        // A denomination with no history is the empty tree / zero redeemed.
        assert_eq!(
            manager
                .get_already_redeemed(&issuer, &recipient, &DenomKey::Token(TOKEN_B))
                .unwrap(),
            0
        );
        assert_ne!(
            manager.reserve_state_digest(&issuer, &DenomKey::Erg),
            manager.reserve_state_digest(&issuer, &DenomKey::Token(TOKEN_A)),
        );
    }

    /// §10 exchange (two-phase, issue #17): the from-edge decrease applies
    /// immediately; the to-edge increase is staged and applied only after the
    /// decrease is confirmed and the reserve is verified unchanged.
    #[test]
    fn exchange_moves_debt_between_denominations() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer_secret = [1u8; 32];
        let recipient_secret = [3u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&recipient_secret);

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        // Exchange 30 ERG for 40 TOKEN_A: from-edge 100 -> 70, to-edge 50 -> 90.
        // ts2 for the follow-up exchange must be newer than ts and both must
        // lie inside the one-hour validity window (N10).
        let ts = exchange_ts() - 2000;
        let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            100,
            70,
            &DenomKey::Token(TOKEN_A),
            50,
            90,
            ts,
        );

        manager
            .exchange_debt(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                70,
                &DenomKey::Token(TOKEN_A),
                90,
                ts,
                &issuer_from,
                &issuer_to,
                &issuer_x,
                &recipient_x,
                "reserve_box",
            )
            .unwrap();

        // Phase 1: the from-edge decrease is applied immediately...
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            70
        );
        let erg_note = manager
            .lookup_note(&issuer, &recipient, &DenomKey::Erg)
            .unwrap();
        assert!(erg_note.verify_signature(&issuer).is_ok());
        assert_eq!(erg_note.timestamp, ts);

        // ...but the to-edge increase is only staged, not applied.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );
        let staged = manager.list_pending_exchanges(None, None).unwrap();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].1.from_new_total, 70);
        assert_eq!(staged[0].1.from_old_total, 100);
        assert_eq!(staged[0].1.to_note.amount_collected, 90);
        assert_eq!(staged[0].1.reserve_box_id, "reserve_box");
        assert!(matches!(
            staged[0].1.status,
            crate::PendingExchangeStatus::Staged
        ));

        // Processing before the decrease is confirmed waits: nothing happens.
        let processed = manager.process_staged_exchanges(&[]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (0, 0));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );

        // Simulate the tracker box update being confirmed: the from-edge
        // decrease is now the committed on-chain state.
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();

        // Phase 2 with an intact reserve: the to-edge increase is applied.
        let observation = crate::ExchangeObservation {
            key: staged[0].0,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (1, 0));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            90
        );
        let tok_note = manager
            .lookup_note(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
            .unwrap();
        assert!(tok_note.verify_signature(&issuer).is_ok());
        assert_eq!(tok_note.timestamp, ts);
        // The applied record is removed; the to-edge note is the completion signal.
        assert!(manager
            .list_pending_exchanges(None, None)
            .unwrap()
            .is_empty());

        // Creditor consent is required: the recipient's exchange signature
        // replaced by an issuer-signed one is rejected and nothing moves.
        // (The first exchange was fully applied above: from-edge 70, to-edge 90.)
        let ts2 = exchange_ts() - 1000;
        let (issuer_from2, issuer_to2, issuer_x2, _recipient_x2) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            70,
            60,
            &DenomKey::Token(TOKEN_A),
            90,
            100,
            ts2,
        );
        let bad_recipient_x = {
            // The exchange message signed by the issuer instead of the recipient.
            let msg_x2 = crate::schnorr::exchange_signing_message(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                70,
                60,
                &DenomKey::Token(TOKEN_A),
                90,
                100,
                ts2,
                &NFT,
            );
            crate::schnorr::schnorr_sign(&msg_x2, &issuer_secret, &issuer).unwrap()
        };
        let result = manager.exchange_debt(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            60,
            &DenomKey::Token(TOKEN_A),
            100,
            ts2,
            &issuer_from2,
            &issuer_to2,
            &issuer_x2,
            &bad_recipient_x,
            "reserve_box",
        );
        assert!(matches!(result, Err(NoteError::InvalidSignature)));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            70
        );
        assert!(manager
            .list_pending_exchanges(None, None)
            .unwrap()
            .is_empty());

        // Same-denomination exchange is rejected.
        assert!(matches!(
            manager.exchange_debt(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                60,
                &DenomKey::Erg,
                60,
                ts2,
                &issuer_from2,
                &issuer_to2,
                &issuer_x2,
                &bad_recipient_x,
                "reserve_box",
            ),
            Err(NoteError::InvalidExchange(_))
        ));
    }

    /// N10: a signed exchange is bound to the exact pre-state it was negotiated
    /// on — an intervening payment on either edge invalidates it — and it
    /// expires after the one-hour validity window.
    #[test]
    fn exchange_rejected_when_held_or_expired() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer_secret = [1u8; 32];
        let recipient_secret = [3u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&recipient_secret);

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        // Sign an exchange: from-edge 100 -> 40, to-edge 50 -> 110.
        let ts = exchange_ts() - 1000;
        let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            100,
            40,
            &DenomKey::Token(TOKEN_A),
            50,
            110,
            ts,
        );

        // Held exchange: the debtor pays 50 ERG more with a note (backdated to
        // before the exchange's timestamp but newer than the edge's note — only
        // per-pair order is enforced for notes), moving the from-edge to 150.
        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 150, ts - 1, DenomKey::Erg),
            )
            .unwrap();

        // Submitting the held exchange now fails: the reconstructed exchange
        // message binds the CURRENT from-edge total (150), not the signed 100.
        let result = manager.exchange_debt(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            40,
            &DenomKey::Token(TOKEN_A),
            110,
            ts,
            &issuer_from,
            &issuer_to,
            &issuer_x,
            &recipient_x,
            "reserve_box",
        );
        assert!(
            matches!(result, Err(NoteError::InvalidSignature)),
            "a held exchange must not survive an intervening payment, got {result:?}"
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            150,
            "the payment must not be erased"
        );

        // Expired exchange: a fresh, otherwise valid exchange signed more than
        // an hour ago is rejected before any signature check.
        let stale_ts = exchange_ts() - 2 * 60 * 60 * 1000;
        let (issuer_from3, issuer_to3, issuer_x3, recipient_x3) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            150,
            100,
            &DenomKey::Token(TOKEN_A),
            50,
            100,
            stale_ts,
        );
        let result = manager.exchange_debt(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            100,
            &DenomKey::Token(TOKEN_A),
            100,
            stale_ts,
            &issuer_from3,
            &issuer_to3,
            &issuer_x3,
            &recipient_x3,
            "reserve_box",
        );
        assert!(
            matches!(&result, Err(NoteError::InvalidExchange(msg)) if msg.contains("validity window")),
            "an expired exchange must be rejected, got {result:?}"
        );
    }

    /// Finding #8: the exchange acceptance check sees the exact pre-mutation
    /// state and a rejection aborts the exchange without mutating anything.
    #[test]
    fn exchange_acceptance_check_sees_premutation_state_and_rejection_aborts() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer_secret = [1u8; 32];
        let recipient_secret = [3u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&recipient_secret);

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        let ts = exchange_ts();
        let sigs = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            100,
            70,
            &DenomKey::Token(TOKEN_A),
            50,
            90,
            ts,
        );

        // The check must observe the exact pre-mutation state: the to-edge note
        // as it exists now (50 TOKEN_A), the issuer's full note set, and the
        // (empty) confirmation records.
        type ObservedState = Option<(u64, u64, usize, usize)>;
        let observed: std::sync::Arc<std::sync::Mutex<ObservedState>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));
        #[allow(clippy::type_complexity)]
        let check = {
            let observed = std::sync::Arc::clone(&observed);
            Box::new(move |view: ExchangeAcceptanceView| {
                let to = view
                    .to_note
                    .as_ref()
                    .map(|n| (n.amount_collected, n.amount_redeemed));
                *observed.lock().unwrap() = Some((
                    to.map(|(c, _)| c).unwrap_or(0),
                    to.map(|(_, r)| r).unwrap_or(0),
                    view.issuer_notes.len(),
                    view.confirmations.len(),
                ));
                Err("test rejection".to_string())
            }) as Box<dyn FnOnce(ExchangeAcceptanceView) -> Result<(), String> + Send>
        };

        let result = manager.exchange_debt_checked(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            70,
            &DenomKey::Token(TOKEN_A),
            90,
            ts,
            &sigs.0,
            &sigs.1,
            &sigs.2,
            &sigs.3,
            "reserve_box",
            Some(check),
        );
        assert!(
            matches!(&result, Err(NoteError::AcceptancePolicy(msg)) if msg.contains("test rejection")),
            "expected a policy rejection, got {result:?}"
        );

        // Nothing moved.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            100
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );

        let observed = observed.lock().unwrap().take().unwrap();
        assert_eq!(
            (observed.0, observed.1),
            (50, 0),
            "to-edge pre-mutation state"
        );
        assert_eq!(observed.2, 2, "issuer notes visible to the check");
        assert_eq!(
            observed.3, 2,
            "one confirmation record per note is visible to the check"
        );

        // An accepting check lets the same (still validly signed) exchange
        // through: the from-edge decrease applies, the to-edge increase is
        // staged (issue #17) and applies once the decrease is confirmed.
        let result = manager.exchange_debt_checked(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            70,
            &DenomKey::Token(TOKEN_A),
            90,
            ts,
            &sigs.0,
            &sigs.1,
            &sigs.2,
            &sigs.3,
            "reserve_box",
            Some(Box::new(|_| Ok(()))),
        );
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            70
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50,
            "to-edge increase must stay staged until the decrease is confirmed"
        );
        let staged = manager.list_pending_exchanges(None, None).unwrap();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].1.to_note.amount_collected, 90);

        // Simulate the confirmation of the from-edge decrease, then apply.
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();
        let observation = crate::ExchangeObservation {
            key: staged[0].0,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (1, 0));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            90
        );
    }

    /// Shared setup for the issue #17 phase-2 tests: add an ERG note (100) and
    /// a TOKEN_A note (50), then stage an exchange taking the ERG edge to 70
    /// and the TOKEN_A edge to 90. Returns the manager, both pubkeys, and the
    /// staged record's from-edge note key.
    fn stage_exchange() -> (TrackerStateManager, [u8; 33], [u8; 33], [u8; 32]) {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer_secret = [1u8; 32];
        let recipient_secret = [3u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&recipient_secret);

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        // Leave headroom for a second exchange later in the test (its
        // timestamp must be newer) while staying inside the validity window.
        let ts = exchange_ts() - 2000;
        let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            100,
            70,
            &DenomKey::Token(TOKEN_A),
            50,
            90,
            ts,
        );
        manager
            .exchange_debt(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                70,
                &DenomKey::Token(TOKEN_A),
                90,
                ts,
                &issuer_from,
                &issuer_to,
                &issuer_x,
                &recipient_x,
                "reserve_box",
            )
            .unwrap();

        let staged_key = manager.list_staged_exchanges().unwrap()[0].key;
        (manager, issuer, recipient, staged_key)
    }

    fn issuer_secret() -> [u8; 32] {
        [1u8; 32]
    }

    fn recipient_secret() -> [u8; 32] {
        [3u8; 32]
    }

    /// Issue #17: a staged exchange is cancelled when the from-denomination
    /// reserve box is no longer unspent — an on-chain reserve action (such as
    /// the creditor's pre-built redemption of the old note) happened during the
    /// staging window. The to-edge increase must NOT be applied then.
    #[test]
    fn exchange_to_edge_cancelled_when_reserve_box_spent() {
        let (mut manager, issuer, recipient, staged_key) = stage_exchange();
        let from_digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(from_digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(from_digest, "tracker_box", 5)
            .unwrap();

        // The reserve box was spent on-chain: no R5 digest available.
        let observation = crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: None,
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (0, 1));

        // The to-edge increase was NOT applied; the from-edge decrease stays.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            70
        );
        let pending = manager.list_pending_exchanges(None, None).unwrap();
        assert_eq!(pending.len(), 1);
        match &pending[0].1.status {
            crate::PendingExchangeStatus::Cancelled { reason } => {
                assert!(
                    reason.contains("no longer unspent"),
                    "unexpected cancel reason: {reason}"
                );
            }
            other => panic!("expected cancelled status, got {other:?}"),
        }

        // Re-processing does nothing: the record is no longer staged.
        let processed = manager
            .process_staged_exchanges(&[crate::ExchangeObservation {
                key: staged_key,
                reserve_r5_digest: None,
            }])
            .unwrap();
        assert_eq!((processed.applied, processed.cancelled), (0, 0));
    }

    /// Issue #17: a staged exchange is cancelled when the reserve box's on-chain
    /// R5 digest diverges from the tracker's reserve-tree digest — the signature
    /// of an unreported on-chain redemption during the staging window.
    #[test]
    fn exchange_to_edge_cancelled_on_reserve_digest_mismatch() {
        let (mut manager, issuer, recipient, staged_key) = stage_exchange();
        let from_digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(from_digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(from_digest, "tracker_box", 5)
            .unwrap();

        // The box is still unspent but its R5 no longer matches the tracker's
        // reserve tree: someone redeemed without telling the tracker.
        let observation = crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: Some([0x9au8; 33]),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (0, 1));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );
        let pending = manager.list_pending_exchanges(None, None).unwrap();
        match &pending[0].1.status {
            crate::PendingExchangeStatus::Cancelled { reason } => {
                assert!(
                    reason.contains("R5 digest"),
                    "unexpected cancel reason: {reason}"
                );
            }
            other => panic!("expected cancelled status, got {other:?}"),
        }
    }

    /// Issue #20: if the phase-1 atomic commit fails, NOTHING changes — the
    /// from-edge note, the staged records, the live tree digest and the
    /// confirmations are all exactly as before, and the exchange can simply be
    /// retried once storage is healthy again.
    #[test]
    fn exchange_phase1_commit_failure_leaves_state_unchanged() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer = pubkey(&issuer_secret());
        let recipient = pubkey(&recipient_secret());

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret(), &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret(),
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        let digest_before = manager.get_state().avl_root_digest;
        let confirmations_before = manager.all_confirmations();

        let ts = exchange_ts();
        let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
            &issuer_secret(),
            &recipient_secret(),
            &DenomKey::Erg,
            100,
            70,
            &DenomKey::Token(TOKEN_A),
            50,
            90,
            ts,
        );
        let do_exchange = |manager: &mut TrackerStateManager| {
            manager.exchange_debt(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                70,
                &DenomKey::Token(TOKEN_A),
                90,
                ts,
                &issuer_from,
                &issuer_to,
                &issuer_x,
                &recipient_x,
                "reserve_box",
            )
        };

        manager
            .storage
            .fail_exchange_commits
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let result = do_exchange(&mut manager);
        assert!(
            matches!(result, Err(NoteError::StorageError(_))),
            "expected injected storage failure, got {result:?}"
        );

        // Everything is unchanged: notes, staged records, tree, confirmations.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            100
        );
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );
        assert!(manager
            .list_pending_exchanges(None, None)
            .unwrap()
            .is_empty());
        assert_eq!(manager.get_state().avl_root_digest, digest_before);
        assert_eq!(manager.all_confirmations(), confirmations_before);

        // After the storage failure clears, the same exchange goes through.
        manager
            .storage
            .fail_exchange_commits
            .store(false, std::sync::atomic::Ordering::SeqCst);
        do_exchange(&mut manager).unwrap();
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            70
        );
        assert_eq!(manager.list_pending_exchanges(None, None).unwrap().len(), 1);
    }

    /// Issue #20: if the phase-2 atomic commit fails, the to-edge note is not
    /// written, the staged record survives as Staged (previously a failed
    /// staged-record delete led to a spurious cancellation of an exchange that
    /// had actually applied), and the next confirmation cycle applies the
    /// exchange exactly once.
    #[test]
    fn exchange_phase2_commit_failure_keeps_staged_and_retries() {
        let (mut manager, issuer, recipient, staged_key) = stage_exchange();
        let from_digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(from_digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(from_digest, "tracker_box", 5)
            .unwrap();

        let digest_before = manager.get_state().avl_root_digest;
        let make_observation = |manager: &TrackerStateManager| crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };

        manager
            .storage
            .fail_exchange_commits
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let result = manager.process_staged_exchanges(&[make_observation(&manager)]);
        assert!(
            matches!(result, Err(NoteError::StorageError(_))),
            "expected injected storage failure, got {result:?}"
        );

        // Nothing changed: to-edge untouched, record still staged, digest kept.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );
        assert_eq!(manager.get_state().avl_root_digest, digest_before);
        let staged = manager.list_pending_exchanges(None, None).unwrap();
        assert_eq!(staged.len(), 1);
        assert!(
            matches!(staged[0].1.status, crate::PendingExchangeStatus::Staged),
            "record must stay staged, got {:?}",
            staged[0].1.status
        );

        // Next cycle, with storage healthy again: applied exactly once.
        manager
            .storage
            .fail_exchange_commits
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let processed = manager
            .process_staged_exchanges(&[make_observation(&manager)])
            .unwrap();
        assert_eq!((processed.applied, processed.cancelled), (1, 0));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            90
        );
        assert!(manager
            .list_pending_exchanges(None, None)
            .unwrap()
            .is_empty());
    }

    /// Issue #20: if the canonical tree rebuild fails AFTER the atomic storage
    /// commit, the previous (valid) tree stays in place, its digest is kept as
    /// the committed state, and `update_state` retries the rebuild until it
    /// succeeds — a half-rebuilt tree is never published.
    #[test]
    fn exchange_rebuild_failure_keeps_old_tree_and_recovers() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer = pubkey(&issuer_secret());
        let recipient = pubkey(&recipient_secret());

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret(), &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret(),
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        let digest_before = manager.get_state().avl_root_digest;
        manager.fail_tree_rebuild = true;

        let ts = exchange_ts();
        let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
            &issuer_secret(),
            &recipient_secret(),
            &DenomKey::Erg,
            100,
            70,
            &DenomKey::Token(TOKEN_A),
            50,
            90,
            ts,
        );
        // The storage commit succeeds; only the in-memory rebuild fails.
        manager
            .exchange_debt(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                70,
                &DenomKey::Token(TOKEN_A),
                90,
                ts,
                &issuer_from,
                &issuer_to,
                &issuer_x,
                &recipient_x,
                "reserve_box",
            )
            .unwrap();

        // Storage has the decrease; the live tree is still the old, valid one.
        assert!(manager.tree_dirty);
        assert_eq!(manager.get_state().avl_root_digest, digest_before);
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            100
        );
        assert_eq!(
            manager
                .lookup_note(&issuer, &recipient, &DenomKey::Erg)
                .unwrap()
                .amount_collected,
            70
        );
        assert_eq!(manager.list_pending_exchanges(None, None).unwrap().len(), 1);

        // Once the rebuild works again, the next state update heals the tree.
        manager.fail_tree_rebuild = false;
        manager.update_state();
        assert!(!manager.tree_dirty);
        assert_ne!(manager.get_state().avl_root_digest, digest_before);
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            70
        );
    }

    /// Issue #20 follow-up: `add_note` stores the note (atomically, with its
    /// index entries) BEFORE updating the in-memory tree, so a storage failure
    /// leaves the tree digest, the confirmations and the stored note all
    /// unchanged — and the same note can simply be re-submitted.
    #[test]
    fn add_note_store_failure_leaves_state_unchanged() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer = pubkey(&issuer_secret());
        let recipient = pubkey(&recipient_secret());

        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret(), &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();

        let digest_before = manager.get_state().avl_root_digest;
        let confirmations_before = manager.all_confirmations();

        manager
            .storage
            .fail_note_store
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let result = manager.add_note(
            &issuer,
            &create_note(&issuer_secret(), &recipient, 150, 1002, DenomKey::Erg),
        );
        assert!(
            matches!(result, Err(NoteError::StorageError(_))),
            "expected injected storage failure, got {result:?}"
        );

        // Nothing changed: not in the tree, not in storage, not in confirmations.
        assert_eq!(manager.get_state().avl_root_digest, digest_before);
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            100
        );
        assert_eq!(
            manager
                .lookup_note(&issuer, &recipient, &DenomKey::Erg)
                .unwrap()
                .amount_collected,
            100
        );
        assert_eq!(manager.all_confirmations(), confirmations_before);

        // After the failure clears, the same note goes through.
        manager
            .storage
            .fail_note_store
            .store(false, std::sync::atomic::Ordering::SeqCst);
        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret(), &recipient, 150, 1002, DenomKey::Erg),
            )
            .unwrap();
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            150
        );
    }

    /// Issue #17: a staged exchange is cancelled when the from-edge commits to
    /// a different value than the exchange's decrease — the tracker state moved
    /// past the exchange (e.g. the issuer issued new debt on the edge).
    #[test]
    fn exchange_cancelled_when_from_edge_commits_different_value() {
        let (mut manager, issuer, recipient, staged_key) = stage_exchange();

        // The issuer issues new debt on the from-edge before the decrease
        // commits: the committed value will not be the exchange's 70.
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret(),
                    &recipient,
                    80,
                    ordinary_now_ms(),
                    DenomKey::Erg,
                ),
            )
            .unwrap();
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();

        let observation = crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (0, 1));
        // The to-edge increase was not applied.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            50
        );
        let pending = manager.list_pending_exchanges(None, None).unwrap();
        match &pending[0].1.status {
            crate::PendingExchangeStatus::Cancelled { reason } => {
                assert!(
                    reason.contains("committed total is 80"),
                    "unexpected cancel reason: {reason}"
                );
            }
            other => panic!("expected cancelled status, got {other:?}"),
        }
    }

    /// Issue #17: a staged exchange is cancelled when the to-edge changed while
    /// staged (a new note was issued on it) — applying the staged note would
    /// lower that edge.
    #[test]
    fn exchange_cancelled_when_to_edge_changes_during_staging() {
        let (mut manager, issuer, recipient, staged_key) = stage_exchange();

        // New debt on the to-edge before the from-edge decrease commits.
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret(),
                    &recipient,
                    60,
                    ordinary_now_ms(),
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();

        let observation = crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (0, 1));
        // The to-edge kept its new (higher) value; the staged 90 was not applied.
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            60
        );
        let pending = manager.list_pending_exchanges(None, None).unwrap();
        match &pending[0].1.status {
            crate::PendingExchangeStatus::Cancelled { reason } => {
                assert!(
                    reason.contains("to-edge changed"),
                    "unexpected cancel reason: {reason}"
                );
            }
            other => panic!("expected cancelled status, got {other:?}"),
        }
    }

    /// Issue #17: a redemption recorded on the to-edge while the exchange is
    /// staged is carried forward when the staged increase is applied.
    #[test]
    fn exchange_applies_with_to_edge_redeemed_carry_forward() {
        let (mut manager, issuer, recipient, staged_key) = stage_exchange();

        // The creditor redeems 10 TOKEN_A (reported) while the exchange is staged.
        manager
            .record_redemption(&issuer, &recipient, &DenomKey::Token(TOKEN_A), 10)
            .unwrap();

        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();

        let observation = crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (1, 0));
        let tok_note = manager
            .lookup_note(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
            .unwrap();
        assert_eq!(tok_note.amount_collected, 90);
        assert_eq!(
            tok_note.amount_redeemed, 10,
            "redeemed amount carried forward"
        );
    }

    /// Issue #17: only one staged exchange may be in flight per (issuer,
    /// recipient) pair; after it resolves, a new exchange is accepted.
    #[test]
    fn only_one_staged_exchange_per_pair() {
        let (mut manager, issuer, recipient, _staged_key) = stage_exchange();

        // A second exchange for the same pair is rejected while one is staged.
        // (The staged one took the edges to 70 ERG / 90 TOKEN_A.)
        let ts2 = exchange_ts() - 1000;
        let issuer_secret = issuer_secret();
        let recipient_secret = recipient_secret();
        let (issuer_from2, issuer_to2, issuer_x2, recipient_x2) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            70,
            60,
            &DenomKey::Token(TOKEN_A),
            90,
            100,
            ts2,
        );
        let result = manager.exchange_debt(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            60,
            &DenomKey::Token(TOKEN_A),
            100,
            ts2,
            &issuer_from2,
            &issuer_to2,
            &issuer_x2,
            &recipient_x2,
            "reserve_box",
        );
        assert!(
            matches!(&result, Err(NoteError::InvalidExchange(msg)) if msg.contains("already staged")),
            "expected an already-staged rejection, got {result:?}"
        );

        // Resolve the staged exchange, then a new exchange is accepted.
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();
        let staged = manager.list_staged_exchanges().unwrap();
        let observation = crate::ExchangeObservation {
            key: staged[0].key,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        manager.process_staged_exchanges(&[observation]).unwrap();

        let result = manager.exchange_debt(
            &issuer,
            &recipient,
            &DenomKey::Erg,
            60,
            &DenomKey::Token(TOKEN_A),
            100,
            ts2,
            &issuer_from2,
            &issuer_to2,
            &issuer_x2,
            &recipient_x2,
            "reserve_box",
        );
        assert!(result.is_ok(), "{result:?}");
    }

    /// Issue #17: staged exchange records survive a restart (binary round-trip
    /// through the pending_exchanges partition) and apply after reopening.
    #[test]
    fn exchange_staged_record_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let issuer_secret = [1u8; 32];
        let recipient_secret = [3u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&recipient_secret);

        let staged_key = {
            let mut manager = TrackerStateManager::new(dir.path());
            manager
                .add_note(
                    &issuer,
                    &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
                )
                .unwrap();
            manager
                .add_note(
                    &issuer,
                    &create_note(
                        &issuer_secret,
                        &recipient,
                        50,
                        1001,
                        DenomKey::Token(TOKEN_A),
                    ),
                )
                .unwrap();
            let ts = exchange_ts();
            let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
                &issuer_secret,
                &recipient_secret,
                &DenomKey::Erg,
                100,
                70,
                &DenomKey::Token(TOKEN_A),
                50,
                90,
                ts,
            );
            manager
                .exchange_debt(
                    &issuer,
                    &recipient,
                    &DenomKey::Erg,
                    70,
                    &DenomKey::Token(TOKEN_A),
                    90,
                    ts,
                    &issuer_from,
                    &issuer_to,
                    &issuer_x,
                    &recipient_x,
                    "box99",
                )
                .unwrap();
            manager.list_staged_exchanges().unwrap()[0].key
        };

        // Reopen: the staged record survives with all fields intact.
        let mut manager = TrackerStateManager::new(dir.path());
        let pending = manager.list_pending_exchanges(None, None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].0, staged_key);
        assert_eq!(pending[0].1.from_new_total, 70);
        assert_eq!(pending[0].1.from_old_total, 100);
        assert_eq!(pending[0].1.to_note.amount_collected, 90);
        assert_eq!(pending[0].1.reserve_box_id, "box99");
        assert!(matches!(
            pending[0].1.status,
            crate::PendingExchangeStatus::Staged
        ));

        // The decrease is still committed-state pending; confirm and apply.
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();
        let observation = crate::ExchangeObservation {
            key: staged_key,
            reserve_r5_digest: Some(
                manager
                    .reserve_state_digest(&issuer, &DenomKey::Erg)
                    .try_into()
                    .unwrap(),
            ),
        };
        let processed = manager.process_staged_exchanges(&[observation]).unwrap();
        assert_eq!((processed.applied, processed.cancelled), (1, 0));
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            90
        );
    }

    /// Issue #17 defense in depth: while an exchange decrease is uncommitted,
    /// committed-state lookup proofs are refused — a redemption built from the
    /// stale committed value would over-redeem the edge.
    #[test]
    fn stale_committed_proof_rejected_during_exchange_window() {
        let dir = tempfile::tempdir().unwrap();
        let issuer_secret = [1u8; 32];
        let recipient_secret = [3u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&recipient_secret);

        let mut manager = TrackerStateManager::new(dir.path());
        manager
            .add_note(
                &issuer,
                &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
            )
            .unwrap();
        manager
            .add_note(
                &issuer,
                &create_note(
                    &issuer_secret,
                    &recipient,
                    50,
                    1001,
                    DenomKey::Token(TOKEN_A),
                ),
            )
            .unwrap();

        // Commit the pre-exchange state (from-edge confirmed at 100).
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx0", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();

        // Stage the exchange: the live from-edge drops to 70 while the
        // committed value stays 100.
        let ts = exchange_ts();
        let (issuer_from, issuer_to, issuer_x, recipient_x) = exchange_sigs(
            &issuer_secret,
            &recipient_secret,
            &DenomKey::Erg,
            100,
            70,
            &DenomKey::Token(TOKEN_A),
            50,
            90,
            ts,
        );
        manager
            .exchange_debt(
                &issuer,
                &recipient,
                &DenomKey::Erg,
                70,
                &DenomKey::Token(TOKEN_A),
                90,
                ts,
                &issuer_from,
                &issuer_to,
                &issuer_x,
                &recipient_x,
                "reserve_box",
            )
            .unwrap();

        // The pre-exchange committed proof (100) is now stale: the live edge is 70.
        let result =
            manager.generate_committed_tracker_lookup_proof(&issuer, &recipient, &DenomKey::Erg);
        assert!(
            matches!(
                &result,
                Err(NoteError::StaleCommittedDebt {
                    committed: 100,
                    local: 70
                })
            ),
            "expected StaleCommittedDebt, got {result:?}"
        );

        // Once the decrease commits, proofs work again (at the new value).
        let digest = manager.get_state().avl_root_digest;
        manager
            .reconcile_with_confirmed_digest(&digest, "tracker_box", 6)
            .unwrap();
        let proof = manager
            .generate_committed_tracker_lookup_proof(&issuer, &recipient, &DenomKey::Erg)
            .unwrap();
        assert_eq!(proof.value, 70u64.to_be_bytes().to_vec());
    }

    /// §7.4 restart-rebuild equality: notes and reserve trees survive a restart
    /// bit-identically (journal replay + note store reload).
    #[test]
    fn restart_rebuild_reproduces_digests() {
        let dir = tempfile::tempdir().unwrap();
        let issuer_secret = [1u8; 32];
        let issuer = pubkey(&issuer_secret);
        let recipient = pubkey(&[2u8; 32]);

        let (root_before, erg_digest_before, tok_digest_before) = {
            let mut manager = TrackerStateManager::new(dir.path());
            manager
                .add_note(
                    &issuer,
                    &create_note(&issuer_secret, &recipient, 100, 1000, DenomKey::Erg),
                )
                .unwrap();
            manager
                .add_note(
                    &issuer,
                    &create_note(
                        &issuer_secret,
                        &recipient,
                        250,
                        1001,
                        DenomKey::Token(TOKEN_A),
                    ),
                )
                .unwrap();
            manager
                .update_already_redeemed(&issuer, &recipient, &DenomKey::Token(TOKEN_A), 1001, 40)
                .unwrap();
            (
                manager.get_state().avl_root_digest,
                manager.reserve_state_digest(&issuer, &DenomKey::Erg),
                manager.reserve_state_digest(&issuer, &DenomKey::Token(TOKEN_A)),
            )
        };

        let manager2 = TrackerStateManager::new(dir.path());
        assert_eq!(manager2.get_state().avl_root_digest, root_before);
        assert_eq!(
            manager2.reserve_state_digest(&issuer, &DenomKey::Erg),
            erg_digest_before
        );
        assert_eq!(
            manager2.reserve_state_digest(&issuer, &DenomKey::Token(TOKEN_A)),
            tok_digest_before
        );
        assert_eq!(
            manager2
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            250
        );
        assert_eq!(
            manager2
                .get_already_redeemed(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
            40
        );
        // Wrong-denomination lookups find nothing.
        assert!(manager2
            .lookup_note(&issuer, &recipient, &DenomKey::Token(TOKEN_B))
            .is_err());
    }
}

/// Exchange timestamp residue (issue #17): an exchange carries the issuer's
/// signature over the to-edge's new total, a standard note message, so it is a
/// valid note on its own. Exchanges use timestamps ending in 995 ms
/// (`EXCHANGE_TS_MS`) and ordinary notes may not, so that note can never be
/// applied through `add_note` (POST /notes) or `update_note`, whoever holds it.
#[cfg(test)]
mod exchange_timestamp_residue_tests {
    use crate::{DenomKey, IouNote, NoteError, TrackerStateManager};
    use secp256k1::{Secp256k1, SecretKey};

    const NFT: [u8; 32] = [0x42; 32];
    const TOKEN_A: [u8; 32] = [0xa5; 32];
    const ISSUER_SECRET: [u8; 32] = [1u8; 32];
    const RECIPIENT_SECRET: [u8; 32] = [3u8; 32];

    fn pubkey(secret_key: &[u8; 32]) -> [u8; 33] {
        let secp = Secp256k1::new();
        let sk = SecretKey::from_slice(secret_key).expect("valid secret key");
        secp256k1::PublicKey::from_secret_key(&secp, &sk).serialize()
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// A owes C 100 ERG (at 1000) and 50 TOKEN_A (at 1001).
    fn two_edges() -> (TrackerStateManager, [u8; 33]) {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer = pubkey(&ISSUER_SECRET);
        let recipient = pubkey(&RECIPIENT_SECRET);
        for (amount, timestamp, denomination) in [
            (100, 1000, DenomKey::Erg),
            (50, 1001, DenomKey::Token(TOKEN_A)),
        ] {
            let note = IouNote::create_and_sign(
                recipient,
                amount,
                timestamp,
                &ISSUER_SECRET,
                &NFT,
                denomination,
            )
            .unwrap();
            manager.add_note(&issuer, &note).unwrap();
        }
        (manager, issuer)
    }

    /// The exchange of 30 ERG for 40 TOKEN_A at `ts` (ERG edge 100 -> 70,
    /// TOKEN_A edge 50 -> 90), signed the N10 way: both parties sign the
    /// exchange message, and the issuer signs each edge's note message at its
    /// new total.
    struct SignedExchange {
        ts: u64,
        issuer_from: [u8; 65],
        issuer_to: [u8; 65],
        issuer_exchange: [u8; 65],
        recipient_exchange: [u8; 65],
    }

    impl SignedExchange {
        fn at(ts: u64) -> Self {
            let issuer = pubkey(&ISSUER_SECRET);
            let recipient = pubkey(&RECIPIENT_SECRET);
            let sign = |secret: &[u8; 32], msg: &[u8], pk: &[u8; 33]| {
                crate::schnorr::schnorr_sign(msg, secret, pk).unwrap()
            };
            let (erg, tok) = (DenomKey::Erg, DenomKey::Token(TOKEN_A));
            let msg_from = crate::schnorr::signing_message(&issuer, &recipient, &erg, 70, ts, &NFT);
            let msg_to = crate::schnorr::signing_message(&issuer, &recipient, &tok, 90, ts, &NFT);
            let msg_exchange = crate::schnorr::exchange_signing_message(
                &issuer, &recipient, &erg, 100, 70, &tok, 50, 90, ts, &NFT,
            );
            Self {
                ts,
                issuer_from: sign(&ISSUER_SECRET, &msg_from, &issuer),
                issuer_to: sign(&ISSUER_SECRET, &msg_to, &issuer),
                issuer_exchange: sign(&ISSUER_SECRET, &msg_exchange, &issuer),
                recipient_exchange: sign(&RECIPIENT_SECRET, &msg_exchange, &recipient),
            }
        }

        /// Submit it (POST /notes/exchange).
        fn submit(&self, manager: &mut TrackerStateManager) -> Result<(), NoteError> {
            manager.exchange_debt(
                &pubkey(&ISSUER_SECRET),
                &pubkey(&RECIPIENT_SECRET),
                &DenomKey::Erg,
                70,
                &DenomKey::Token(TOKEN_A),
                90,
                self.ts,
                &self.issuer_from,
                &self.issuer_to,
                &self.issuer_exchange,
                &self.recipient_exchange,
                "reserve_box",
            )
        }

        /// The note anyone holding the issuer's to-edge signature can submit
        /// on its own: the to-edge at its new total.
        fn to_edge_note(&self) -> IouNote {
            IouNote::new(
                pubkey(&RECIPIENT_SECRET),
                90,
                0,
                self.ts,
                self.issuer_to,
                NFT,
                DenomKey::Token(TOKEN_A),
            )
        }
    }

    /// (ERG total, TOKEN_A total) of the pair.
    fn totals(manager: &TrackerStateManager) -> (u64, u64) {
        let (issuer, recipient) = (pubkey(&ISSUER_SECRET), pubkey(&RECIPIENT_SECRET));
        (
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Token(TOKEN_A))
                .unwrap(),
        )
    }

    /// Commit the current state in a confirmed tracker box, then run phase 2
    /// on the staged exchange, observing its from-reserve box as intact or as
    /// spent. Returns (applied, cancelled).
    fn commit_and_run_phase_2(
        manager: &mut TrackerStateManager,
        reserve_intact: bool,
    ) -> (usize, usize) {
        let digest = manager.get_state().avl_root_digest;
        manager.mark_notes_pending(digest, "tx1", 1).unwrap();
        manager
            .confirm_pending_notes(digest, "tracker_box", 5)
            .unwrap();
        let key = manager.list_staged_exchanges().unwrap()[0].key;
        let reserve_r5_digest = reserve_intact.then(|| {
            manager
                .reserve_state_digest(&pubkey(&ISSUER_SECRET), &DenomKey::Erg)
                .try_into()
                .unwrap()
        });
        let processed = manager
            .process_staged_exchanges(&[crate::ExchangeObservation {
                key,
                reserve_r5_digest,
            }])
            .unwrap();
        (processed.applied, processed.cancelled)
    }

    fn assert_reserved(result: Result<(), NoteError>, what: &str) {
        assert!(
            matches!(result, Err(NoteError::ReservedTimestamp)),
            "{}: {:?}",
            what,
            result
        );
    }

    #[test]
    fn an_exchange_timestamp_must_end_in_995_ms() {
        let (mut manager, _) = two_edges();
        let digest = manager.get_state().avl_root_digest;
        let slot = crate::exchange_timestamp(now_ms());
        // Validly signed exchanges at other residues, in the second before `slot`.
        let second_before = slot - crate::EXCHANGE_TS_MS - 1000;
        for ms in [0, 500, 994, 996, 999] {
            let result = SignedExchange::at(second_before + ms).submit(&mut manager);
            assert!(
                matches!(&result, Err(NoteError::InvalidExchange(msg)) if msg.contains("995 ms")),
                "residue {}: {:?}",
                ms,
                result
            );
        }
        // The refused exchanges changed nothing.
        assert_eq!(manager.get_state().avl_root_digest, digest);
        assert!(manager
            .list_pending_exchanges(None, None)
            .unwrap()
            .is_empty());
        assert_eq!(totals(&manager), (100, 50));

        SignedExchange::at(slot).submit(&mut manager).unwrap();
        assert_eq!(totals(&manager), (70, 50));
    }

    /// The issuer signed first, so the creditor holds the issuer's to-edge
    /// signature before the exchange is submitted.
    #[test]
    fn an_unsubmitted_exchange_to_edge_note_is_no_ordinary_note() {
        let (mut manager, issuer) = two_edges();
        let exchange = SignedExchange::at(crate::exchange_timestamp(now_ms()));
        let to_note = exchange.to_edge_note();
        // The to-edge note is a valid note message on its own...
        assert!(to_note.verify_signature(&issuer).is_ok());
        // ...but add_note (POST /notes) does not apply it.
        assert_reserved(manager.add_note(&issuer, &to_note), "add_note");
        assert_eq!(totals(&manager), (100, 50));

        // The exchange itself still goes through.
        exchange.submit(&mut manager).unwrap();
        assert_eq!(totals(&manager), (70, 50));
    }

    #[test]
    fn a_staged_exchange_to_edge_note_is_no_ordinary_note() {
        let (mut manager, issuer) = two_edges();
        let exchange = SignedExchange::at(crate::exchange_timestamp(now_ms()));
        exchange.submit(&mut manager).unwrap();
        let to_note = exchange.to_edge_note();
        // Neither add_note (POST /notes) nor update_note applies the to-edge
        // note while the exchange is staged.
        assert_reserved(manager.add_note(&issuer, &to_note), "add_note");
        assert_reserved(manager.update_note(&issuer, &to_note), "update_note");
        assert_eq!(totals(&manager), (70, 50));

        // Phase 2 applies it once the decrease is committed and the reserve is intact.
        assert_eq!(commit_and_run_phase_2(&mut manager, true), (1, 0));
        assert_eq!(totals(&manager), (70, 90));
    }

    #[test]
    fn a_cancelled_exchange_to_edge_note_is_no_ordinary_note() {
        let (mut manager, issuer) = two_edges();
        let exchange = SignedExchange::at(crate::exchange_timestamp(now_ms()));
        exchange.submit(&mut manager).unwrap();
        // The from-reserve box was spent while the exchange was staged (for
        // example by a redemption of the old from-edge total): phase 2 cancels.
        assert_eq!(commit_and_run_phase_2(&mut manager, false), (0, 1));
        // The to-edge increase stays unapplied.
        assert_reserved(
            manager.add_note(&issuer, &exchange.to_edge_note()),
            "add_note",
        );
        assert_eq!(totals(&manager), (70, 50));
    }

    #[test]
    fn an_ordinary_note_may_not_end_in_995_ms() {
        let mut manager = TrackerStateManager::new_with_temp_storage();
        let issuer = pubkey(&ISSUER_SECRET);
        let recipient = pubkey(&[2u8; 32]);
        let note = |amount: u64, ts: u64| {
            IouNote::create_and_sign(recipient, amount, ts, &ISSUER_SECRET, &NFT, DenomKey::Erg)
                .unwrap()
        };
        assert_reserved(manager.add_note(&issuer, &note(10, 1995)), "add_note");
        assert_reserved(manager.update_note(&issuer, &note(10, 1995)), "update_note");
        for (amount, ts) in [(10, 1994), (20, 1996), (30, 2999)] {
            manager.add_note(&issuer, &note(amount, ts)).unwrap();
        }
        assert_eq!(
            manager
                .get_total_debt(&issuer, &recipient, &DenomKey::Erg)
                .unwrap(),
            30
        );
    }

    #[test]
    fn exchange_timestamp_is_the_latest_exchange_slot() {
        for (now, slot) in [
            (1_700_000_000_995, 1_700_000_000_995),
            (1_700_000_000_996, 1_700_000_000_995),
            (1_700_000_001_000, 1_700_000_000_995),
            (1_700_000_001_994, 1_700_000_000_995),
            (1_700_000_001_995, 1_700_000_001_995),
        ] {
            assert_eq!(crate::exchange_timestamp(now), slot, "now = {}", now);
            assert!(crate::is_exchange_timestamp(slot));
        }
    }

    #[test]
    fn ordinary_note_timestamp_steps_off_the_exchange_residue() {
        assert_eq!(
            crate::ordinary_note_timestamp(1_700_000_000_995),
            1_700_000_000_994
        );
        for now in [
            1_700_000_000_000,
            1_700_000_000_994,
            1_700_000_000_996,
            1_700_000_000_999,
        ] {
            assert_eq!(crate::ordinary_note_timestamp(now), now);
        }
    }
}
