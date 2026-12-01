//! Integration tests for redemption API endpoints
//!
//! This module tests the redemption-related HTTP endpoints:
//! - POST /redeem/complete: Complete redemption
//! - GET /proof/redemption: Get redemption proof
//! - POST /redemption/prepare: Prepare redemption data
//! - POST /tracker/signature: Request tracker signature
//!
//! Tests use the direct handler call pattern (Pattern A) with mock AppState,
//! reusing the create_mock_app_state helper from http_api_integration_tests.rs.
//!
//! NOTE: These tests use persistent storage (Fjall/LSM-tree) which creates
//! directories on disk. Due to storage locking, tests should be run with
//! --test-threads=1 to avoid conflicts between parallel test executions.
//! Example: cargo test -p basis_server --test redemption_api_integration_tests -- --test-threads=1

#[cfg(test)]
mod redemption_api_tests {
    use axum::http::StatusCode;
    use basis_server::{
        api::{
            check_acceptance, complete_redemption, get_redemption_proof, prepare_redemption,
            request_tracker_signature,
        },
        models::{
            CheckAcceptanceRequest, CompleteRedemptionRequest, RedemptionPreparationRequest,
            TrackerSignatureRequest,
        },
        redemption_build::{build_redemption, RedemptionBuildRequest},
        AppState, TrackerCommand,
    };
    use basis_store::schnorr::generate_keypair;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::mpsc;

    /// Global lock to serialize Fjall storage initialization across concurrent tests.
    ///
    /// Fjall's keyspace creation can race when multiple databases are opened
    /// concurrently in the same process, leading to intermittent "No such file or
    /// directory" errors. Holding this lock while creating test storage avoids that.
    static STORAGE_INIT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    // ============================================================================
    // Test helper: create mock app state with tracker thread handling redemption commands
    // ============================================================================

    async fn create_mock_app_state() -> AppState {
        create_mock_app_state_with_acceptance(
            basis_server::acceptance::config::AcceptanceConfig::empty(),
        )
        .await
    }

    async fn create_mock_app_state_with_acceptance(
        acceptance: basis_server::acceptance::config::AcceptanceConfig,
    ) -> AppState {
        create_mock_app_state_with_options(acceptance, true, "http://localhost:9053").await
    }

    /// Full mock-state constructor: allows overriding acceptance-policy
    /// enforcement (`[redemption] enforce_acceptance_policy`) and the Ergo node
    /// URL (so tests can point at a local mock node).
    async fn create_mock_app_state_with_options(
        acceptance: basis_server::acceptance::config::AcceptanceConfig,
        enforce_acceptance_policy: bool,
        node_url: &str,
    ) -> AppState {
        let (tx, mut rx) = mpsc::channel(100);
        let event_store = Arc::new(basis_server::store::EventStore::new().await.unwrap());

        // Unique temporary directory for this test invocation.
        let temp_dir = tempfile::tempdir().unwrap();
        let data_dir = temp_dir.path();

        // Create a default NodeConfig for the scanner
        let config = basis_store::ergo_scanner::NodeConfig {
            node_url: node_url.to_string(),
            ..Default::default()
        };
        let ergo_scanner = Arc::new(tokio::sync::Mutex::new(
            basis_store::ergo_scanner::ServerState::new(config, data_dir).unwrap(),
        ));
        let reserve_tracker = Arc::new(tokio::sync::Mutex::new(basis_store::ReserveTracker::new()));

        // Spawn tracker thread for tests
        tokio::task::spawn_blocking(move || {
            use basis_store::{RedemptionManager, TrackerStateManager};

            tracing::debug!("Test tracker thread started");
            let tracker = TrackerStateManager::new_with_temp_storage();
            let mut redemption_manager = RedemptionManager::new(tracker);

            while let Some(cmd) = rx.blocking_recv() {
                tracing::debug!("Test tracker thread received command: {:?}", cmd);
                match cmd {
                    TrackerCommand::AddNote {
                        issuer_pubkey,
                        note,
                        response_tx,
                    } => {
                        let result = redemption_manager.tracker.add_note(&issuer_pubkey, &note);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetNotesByIssuer {
                        issuer_pubkey,
                        response_tx,
                    } => {
                        let result = redemption_manager.tracker.get_issuer_notes(&issuer_pubkey);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetNotesByRecipient {
                        recipient_pubkey,
                        response_tx,
                    } => {
                        let result = redemption_manager
                            .tracker
                            .get_recipient_notes(&recipient_pubkey);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetNoteByIssuerAndRecipient {
                        issuer_pubkey,
                        recipient_pubkey,
                        denomination,
                        response_tx,
                    } => {
                        let result = redemption_manager.tracker.get_note_optional(
                            &issuer_pubkey,
                            &recipient_pubkey,
                            &denomination,
                        );
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::CompleteRedemption {
                        issuer_pubkey,
                        recipient_pubkey,
                        redeemed_amount,
                        new_already_redeemed,
                        denomination: _,
                        response_tx,
                    } => {
                        let result = redemption_manager.complete_redemption(
                            &issuer_pubkey,
                            &recipient_pubkey,
                            &basis_store::DenomKey::Erg,
                            redeemed_amount,
                            new_already_redeemed,
                        );
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetNotes { response_tx } => {
                        let result = Ok(Vec::new());
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GenerateProof {
                        issuer_pubkey: _,
                        recipient_pubkey: _,
                        denomination: _,
                        response_tx,
                    } => {
                        let mock_proof = basis_store::NoteProof {
                            note: basis_store::IouNote::new(
                                [0u8; 33],
                                0,
                                0,
                                0,
                                [0u8; 65],
                                [0x42; 32],
                                basis_store::DenomKey::Erg,
                            ),
                            avl_proof: vec![1, 2, 3, 4],
                            operations: vec![],
                        };
                        let result = Ok(mock_proof);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetTrackerLookupProof {
                        issuer_pubkey: _,
                        recipient_pubkey: _,
                        denomination: _,
                        response_tx,
                    } => {
                        let mock_proof = basis_store::TrackerLookupProof {
                            key: vec![0u8; 64],
                            value: vec![0u8; 8],
                            proof: vec![1, 2, 3, 4],
                        };
                        let _ = response_tx.send(Ok(mock_proof));
                    }
                    TrackerCommand::GetCommittedTrackerLookupProof {
                        issuer_pubkey,
                        recipient_pubkey,
                        denomination: _,
                        response_tx,
                    } => {
                        // Use the real committed-state proof path so tests exercise
                        // the confirmation gating (issue #15 S6).
                        let result = redemption_manager
                            .tracker
                            .generate_committed_tracker_lookup_proof(
                                &issuer_pubkey,
                                &recipient_pubkey,
                                &basis_store::DenomKey::Erg,
                            );
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetReserveLookupProof {
                        issuer_pubkey: _,
                        recipient_pubkey: _,
                        denomination: _,
                        response_tx,
                    } => {
                        let mock_proof = basis_store::ReserveLookupProof {
                            key: vec![0u8; 64],
                            value: vec![0u8; 8],
                            proof: Some(vec![1, 2, 3, 4]),
                        };
                        let _ = response_tx.send(Ok(mock_proof));
                    }
                    TrackerCommand::GetReserveInsertProof {
                        issuer_pubkey: _,
                        recipient_pubkey: _,
                        timestamp: _,
                        new_already_redeemed: _,
                        denomination: _,
                        response_tx,
                    } => {
                        let _ = response_tx.send(Ok((vec![1, 2, 3, 4], vec![5, 6, 7, 8])));
                    }
                    TrackerCommand::GetNotesByRecipientWithIssuer {
                        recipient_pubkey: _,
                        response_tx,
                    } => {
                        let _ = response_tx.send(Ok(Vec::new()));
                    }
                    TrackerCommand::GetConfirmation {
                        issuer_pubkey,
                        recipient_pubkey,
                        denomination: _,
                        response_tx,
                    } => {
                        let result = Ok(redemption_manager.tracker.get_confirmation(
                            &issuer_pubkey,
                            &recipient_pubkey,
                            &basis_store::DenomKey::Erg,
                        ));
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetAllConfirmations { response_tx } => {
                        let _ = response_tx.send(redemption_manager.tracker.all_confirmations());
                    }
                    TrackerCommand::PrepareTrackerUpdate { response_tx } => {
                        let result = redemption_manager.tracker.prepare_tracker_update();
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::MarkNotesPending {
                        digest,
                        tx_id,
                        submitted_height,
                        response_tx,
                    } => {
                        let result = redemption_manager.tracker.mark_notes_pending(
                            digest,
                            &tx_id,
                            submitted_height,
                        );
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::ConfirmPendingNotes {
                        digest,
                        box_id,
                        height,
                        response_tx,
                    } => {
                        let result = redemption_manager
                            .tracker
                            .confirm_pending_notes(digest, &box_id, height);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::RevertPendingNotes { response_tx } => {
                        let result = redemption_manager.tracker.revert_pending_notes();
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::GetReserveStateDigest {
                        issuer_pubkey,
                        denomination,
                        response_tx,
                    } => {
                        let digest = redemption_manager
                            .tracker
                            .reserve_state_digest(&issuer_pubkey, &denomination);
                        let _ = response_tx.send(digest);
                    }
                    TrackerCommand::ReconcileWithConfirmedDigest {
                        digest,
                        box_id,
                        height,
                        response_tx,
                    } => {
                        let result = redemption_manager
                            .tracker
                            .reconcile_with_confirmed_digest(&digest, &box_id, height);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::ApplyChainReserveOps {
                        issuer_pubkey,
                        denomination,
                        ops,
                        sync_point,
                        expected_digest,
                        response_tx,
                    } => {
                        let result = redemption_manager.tracker.apply_chain_reserve_ops(
                            &issuer_pubkey,
                            &denomination,
                            &ops,
                            sync_point,
                            expected_digest,
                        );
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::ExchangeNotes {
                        issuer_pubkey,
                        recipient_pubkey,
                        from_denomination,
                        from_new_total,
                        to_denomination,
                        to_new_total,
                        timestamp,
                        issuer_from_signature,
                        issuer_to_signature,
                        issuer_exchange_signature,
                        recipient_exchange_signature,
                        from_reserve_box_id,
                        acceptance_check,
                        response_tx,
                    } => {
                        // Mirror the production hook: the acceptance check runs
                        // inside the store against the pre-mutation state,
                        // atomically with the mutation (finding #8).
                        let result = redemption_manager.tracker.exchange_debt_checked(
                            &issuer_pubkey,
                            &recipient_pubkey,
                            &from_denomination,
                            from_new_total,
                            &to_denomination,
                            to_new_total,
                            timestamp,
                            &issuer_from_signature,
                            &issuer_to_signature,
                            &issuer_exchange_signature,
                            &recipient_exchange_signature,
                            &from_reserve_box_id,
                            acceptance_check.map(|check| check.0),
                        );
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::ListStagedExchanges { response_tx } => {
                        let result = redemption_manager.tracker.list_staged_exchanges();
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::ProcessStagedExchanges {
                        observations,
                        response_tx,
                    } => {
                        let result = redemption_manager
                            .tracker
                            .process_staged_exchanges(&observations);
                        let _ = response_tx.send(result);
                    }
                    TrackerCommand::ListPendingExchanges {
                        issuer_pubkey,
                        recipient_pubkey,
                        response_tx,
                    } => {
                        let result = redemption_manager.tracker.list_pending_exchanges(
                            issuer_pubkey.as_ref(),
                            recipient_pubkey.as_ref(),
                        );
                        let _ = response_tx.send(result);
                    }
                }
            }
        });

        // Create a minimal config for testing
        let test_config = std::sync::Arc::new(basis_server::config::AppConfig {
            server: basis_server::config::ServerConfig {
                host: "127.0.0.1".to_string(),
                port: 3048,
                data_dir: Some(data_dir.to_string_lossy().to_string()),
                database_url: Some("sqlite::memory:".to_string()),
                tls_cert_path: None,
                tls_key_path: None,
                auth: basis_server::config::AuthConfig::default(),
                reserve_creation_max_erg_nano: 10_000_000_000,
                reserve_creation_max_token_amount: 1_000_000_000,
                redemption_build_max_per_pair_per_hour: 60,
                redemption_build_max_per_issuer_per_hour: 240,
            },
            ergo: basis_server::config::ErgoConfig {
                scanner: basis_store::ergo_scanner::NodeConfig {
                    node_url: node_url.to_string(),
                    ..Default::default()
                },
                wallet: Default::default(),
                basis_reserve_contract_p2s: "test".to_string(),
                basis_token_reserve_contract_p2s: "test_token".to_string(),
                tracker_nft_id: Some(
                    "69c5d7a4df2e72252b0015d981876fe338ca240d5576d4e731dfd848ae18fe2b".to_string(),
                ),
                reserve_tokens: Default::default(),
                tracker_public_key: Some(
                    "9fRusAarL1KkrWQVsxSRVYnvWxaAT2A96cKtNn9tvPh5XUyCisr33".to_string(),
                ),
                tracker_secret_key: None,
            },
            transaction: basis_server::config::TransactionConfig {
                fee: 1000000,
                change_address: None,
            },
            acceptance,
            redemption: basis_server::config::RedemptionConfig {
                enforce_acceptance_policy,
            },
            confirmation: basis_server::config::ConfirmationConfig::default(),
        });

        let temp_dir = std::env::temp_dir().join(format!(
            "basis_test_tracker_storage_redemption_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&temp_dir).expect("Failed to create temp directory");

        let (tracker_storage, policy_storage) = {
            let _guard = STORAGE_INIT_LOCK.lock().unwrap();
            let tracker_storage = basis_store::persistence::TrackerStorage::open(&temp_dir)
                .expect("Failed to create tracker storage");
            let policy_storage =
                basis_store::persistence::AcceptancePolicyStorage::open(temp_dir.join("policies"))
                    .expect("Failed to create policy storage");
            (tracker_storage, policy_storage)
        };

        AppState {
            tx,
            event_store,
            ergo_scanner,
            reserve_tracker,
            config: test_config,
            shared_tracker_state: std::sync::Arc::new(tokio::sync::Mutex::new(
                basis_server::tracker_box_updater::SharedTrackerState::new(),
            )),
            tracker_storage,
            acceptance_predicate: None,
            policy_storage,
            pending_redemptions: std::sync::Arc::new(
                basis_server::redemption_build::PendingRedemptionRegistry::new(),
            ),
            redemption_build_rate: std::sync::Arc::new(
                basis_server::redemption_build::BuildRateLimiter::new(),
            ),
        }
    }

    /// Helper to add a note to the tracker for testing
    async fn add_test_note(
        state: &AppState,
        issuer_secret: &[u8; 32],
        issuer_pubkey: &str,
        recipient_pubkey: &str,
        amount: u64,
        timestamp: u64,
    ) {
        let recipient_bytes = hex::decode(recipient_pubkey).unwrap();
        let recipient_arr: [u8; 33] = recipient_bytes.try_into().unwrap();

        let note = basis_store::IouNote::create_and_sign(
            recipient_arr,
            amount,
            timestamp,
            issuer_secret,
            &[0x42; 32],
            basis_store::DenomKey::Erg,
        )
        .unwrap();

        let issuer_bytes = hex::decode(issuer_pubkey).unwrap();
        let issuer_arr: [u8; 33] = issuer_bytes.try_into().unwrap();

        let (response_tx, response_rx) = tokio::sync::oneshot::channel();
        let cmd = TrackerCommand::AddNote {
            issuer_pubkey: issuer_arr,
            note,
            response_tx,
        };

        state.tx.send(cmd).await.unwrap();
        let result = response_rx.await.unwrap();
        result.expect("add_test_note: AddNote failed");
    }

    /// Helper to store a reserve for the issuer in the scanner's reserve storage
    /// Add a reserve to the in-memory tracker — the data source the
    /// acceptance-policy collateral lookup consults (same as
    /// `ensure_single_issuer_reserve` and the acceptance predicates).
    async fn add_tracker_reserve(state: &AppState, issuer_pubkey: &str, collateral: u64) {
        let tracker = state.reserve_tracker.lock().await;
        tracker
            .update_reserve(basis_store::ExtendedReserveInfo {
                base_info: basis_store::ReserveInfo {
                    collateral_amount: collateral,
                    last_updated_height: 0,
                    contract_address: "test".to_string(),
                    tracker_nft_id: "test".to_string(),
                    refund_initiation_height: 0,
                    reserve_token_id: String::new(),
                },
                total_debt: 0,
                box_id: format!("box_{}", issuer_pubkey),
                owner_pubkey: issuer_pubkey.to_string(),
                last_updated_timestamp: 0,
            })
            .expect("Failed to update test tracker reserve");
    }

    async fn add_test_reserve(state: &AppState, issuer_pubkey: &str, collateral: u64) {
        let scanner = state.ergo_scanner.lock().await;
        scanner
            .reserve_storage()
            .store_reserve(&basis_store::reserve_tracker::ExtendedReserveInfo {
                base_info: basis_store::ReserveInfo {
                    collateral_amount: collateral,
                    last_updated_height: 0,
                    contract_address: "test".to_string(),
                    tracker_nft_id: "test".to_string(),
                    refund_initiation_height: 0,
                    reserve_token_id: String::new(),
                },
                total_debt: 0,
                box_id: format!("box_{}", issuer_pubkey),
                owner_pubkey: issuer_pubkey.to_string(),
                last_updated_timestamp: 0,
            })
            .expect("Failed to store test reserve");
    }

    /// Spawn a minimal mock Ergo node that answers `GET /utxo/byId/{id}` with a
    /// single unspent reserve box JSON whose R5 register holds `r5_hex`. Any
    /// other request also gets the same box JSON — the `/redemption/build` flow
    /// only calls `box_details` before the acceptance-policy check, which is
    /// what these tests exercise. Returns the base URL (`http://127.0.0.1:PORT`).
    async fn spawn_mock_node_with_reserve_box(value: u64, r5_hex: String) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock node");
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let body = format!(
                "{{\"boxId\":\"{}\",\"value\":{},\"ergoTree\":\"00\",\"assets\":[],\"additionalRegisters\":{{\"R5\":\"{}\"}}}}",
                "00".repeat(32),
                value,
                r5_hex
            );
            loop {
                let (mut socket, _) = match listener.accept().await {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let body = body.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    // Read the request head; the path is not inspected.
                    let _ = socket.read(&mut buf).await;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{}", addr)
    }

    /// R5 register value whose digest (`r5[2..68]`) matches the tracker's
    /// current reserve AVL tree root digest. The mock tracker thread starts
    /// with an empty reserve tree and redemption tests never complete a
    /// redemption, so the digest equals that of a fresh, empty tree.
    fn reserve_r5_matching_tracker() -> String {
        let digest = hex::encode(
            basis_store::TrackerStateManager::new_with_temp_storage()
                .reserve_state_digest(&[1u8; 33], &basis_store::DenomKey::Erg),
        );
        format!("64{}00", digest)
    }

    /// Collateralization-only global acceptance config for policy-check tests
    fn collateral_acceptance(min_ratio: f64) -> basis_server::acceptance::config::AcceptanceConfig {
        use basis_server::acceptance::config::{AcceptanceConfig, DefaultPolicy, PredicateConfig};
        AcceptanceConfig {
            default: DefaultPolicy::Reject,
            root: None,
            predicates: vec![PredicateConfig::Collateralization {
                name: "collat".to_string(),
                min_ratio,
            }],
        }
    }

    // ============================================================================
    // POST /redemption/build acceptance-policy tests
    // ============================================================================

    #[tokio::test]
    async fn test_build_redemption_rejected_when_would_violate_holder_policy() {
        // Same ratio math as the /redeem case, scaled above the 1_000_000
        // nanoERG minimum reserve remainder: C=1_900_000, D=2_500_000 (ratio
        // 0.76), global min_ratio 0.75. Redeeming 400_000 moves the ratio to
        // 1_500_000/2_100_000 = 0.714 < 0.75: newly violates the other holder's
        // policy. Reserve selection requires the mock node to report the box
        // unspent with R5 matching the tracker's reserve tree.
        let node_url =
            spawn_mock_node_with_reserve_box(1_900_000, reserve_r5_matching_tracker()).await;
        let state =
            create_mock_app_state_with_options(collateral_acceptance(0.75), true, &node_url).await;

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let (_redeemer_secret, redeemer_pubkey) = generate_keypair();
        let redeemer_hex = hex::encode(redeemer_pubkey);
        let (_holder_secret, holder_pubkey) = generate_keypair();
        let holder_hex = hex::encode(holder_pubkey);

        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &redeemer_hex,
            1_000_000,
            1000,
        )
        .await;
        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &holder_hex,
            1_500_000,
            2000,
        )
        .await;
        add_test_reserve(&state, &issuer_hex, 1_900_000).await;

        let request = RedemptionBuildRequest {
            issuer_pubkey: issuer_hex,
            recipient_pubkey: redeemer_hex,
            amount: 400_000,
            timestamp: 1000,
            issuer_signature: "01".repeat(65),
            emergency: false,
            tracker_box_id: None,
            change_address: None,

            denomination: String::new(),
            fee_box_ids: vec![],
        };

        let response =
            build_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(
            response.0,
            StatusCode::BAD_REQUEST,
            "body: {:?}",
            response.1
        );
        let body = &response.1;
        assert!(!body.success);
        let error = body.error.as_deref().unwrap_or("");
        assert!(
            error.contains("failed_policy_violation"),
            "expected failed_policy_violation, got: {}",
            error
        );
    }

    #[tokio::test]
    async fn test_build_redemption_rejected_when_not_oldest_note() {
        // Distressed reserve: C=1_100_000, D=2_000_000 (ratio 0.55), global
        // min_ratio 1.0 — every holder's policy is already violated, so only
        // the oldest note may redeem. The redeemer's note (ts 2000) is newer
        // than the holder's (ts 1000).
        let node_url =
            spawn_mock_node_with_reserve_box(1_100_000, reserve_r5_matching_tracker()).await;
        let state =
            create_mock_app_state_with_options(collateral_acceptance(1.0), true, &node_url).await;

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let (_redeemer_secret, redeemer_pubkey) = generate_keypair();
        let redeemer_hex = hex::encode(redeemer_pubkey);
        let (_holder_secret, holder_pubkey) = generate_keypair();
        let holder_hex = hex::encode(holder_pubkey);

        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &redeemer_hex,
            800_000,
            2000,
        )
        .await;
        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &holder_hex,
            1_200_000,
            1000,
        )
        .await;
        add_test_reserve(&state, &issuer_hex, 1_100_000).await;

        let request = RedemptionBuildRequest {
            issuer_pubkey: issuer_hex,
            recipient_pubkey: redeemer_hex,
            amount: 100_000,
            timestamp: 2000,
            issuer_signature: "01".repeat(65),
            emergency: false,
            tracker_box_id: None,
            change_address: None,

            denomination: String::new(),
            fee_box_ids: vec![],
        };

        let response =
            build_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(
            response.0,
            StatusCode::BAD_REQUEST,
            "body: {:?}",
            response.1
        );
        let body = &response.1;
        assert!(!body.success);
        let error = body.error.as_deref().unwrap_or("");
        assert!(
            error.contains("failed_not_oldest_note"),
            "expected failed_not_oldest_note, got: {}",
            error
        );
        assert!(
            error.contains("1000"),
            "expected oldest timestamp in message, got: {}",
            error
        );
    }

    // ============================================================================
    // POST /acceptance/check liability-source regression test
    // ============================================================================

    #[tokio::test]
    async fn test_acceptance_check_uses_note_derived_liabilities() {
        // Regression test for the finding that collateralization used the
        // unmaintained reserve `total_debt` placeholder (always 0) instead of
        // the issuer's real liabilities. Setup: collateral 1000, one existing
        // note of 800 to holder A, global min_ratio 1.0.
        // - candidate total_debt 100 -> liabilities 900, ratio 1.11 >= 1.0 -> accept
        // - candidate total_debt 300 -> liabilities 1100, ratio 0.91 < 1.0 -> reject
        // With the old placeholder (0 debt) both would have been accepted.
        let mut state = create_mock_app_state_with_acceptance(collateral_acceptance(1.0)).await;
        state.acceptance_predicate =
            basis_server::acceptance::builder::build_predicate_tree(collateral_acceptance(1.0))
                .unwrap()
                .map(std::sync::Arc::from);

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let (_holder_secret, holder_pubkey) = generate_keypair();
        let holder_hex = hex::encode(holder_pubkey);
        let (_candidate_secret, candidate_pubkey) = generate_keypair();
        let candidate_hex = hex::encode(candidate_pubkey);

        add_test_note(&state, &issuer_secret, &issuer_hex, &holder_hex, 800, 1000).await;

        // Reserve with 1000 collateral; total_debt stays the unmaintained
        // placeholder value 0 and must NOT be used as the liability source.
        state
            .reserve_tracker
            .lock()
            .await
            .update_reserve(basis_store::reserve_tracker::ExtendedReserveInfo {
                base_info: basis_store::ReserveInfo {
                    collateral_amount: 1000,
                    last_updated_height: 0,
                    contract_address: "test".to_string(),
                    tracker_nft_id: "test".to_string(),
                    refund_initiation_height: 0,
                    reserve_token_id: String::new(),
                },
                total_debt: 0,
                box_id: "box1".to_string(),
                owner_pubkey: issuer_hex.clone(),
                last_updated_timestamp: 0,
            })
            .unwrap();

        let accept_request = CheckAcceptanceRequest {
            issuer_pubkey: issuer_hex.clone(),
            total_debt: 100,
            recipient_pubkey: Some(candidate_hex.clone()),

            denomination: String::new(),
        };
        let response = check_acceptance(
            axum::extract::State(state.clone()),
            axum::extract::Json(accept_request),
        )
        .await;
        assert_eq!(response.0, StatusCode::OK, "body: {:?}", response.1);
        let body = &response.1;
        let data = body.data.as_ref().expect("expected data in response");
        assert!(
            data.acceptable,
            "900 liabilities against 1000 collateral at min_ratio 1.0 should be acceptable: {:?}",
            data.reason
        );

        let reject_request = CheckAcceptanceRequest {
            issuer_pubkey: issuer_hex,
            total_debt: 300,
            recipient_pubkey: Some(candidate_hex),

            denomination: String::new(),
        };
        let response = check_acceptance(
            axum::extract::State(state),
            axum::extract::Json(reject_request),
        )
        .await;
        assert_eq!(response.0, StatusCode::OK, "body: {:?}", response.1);
        let body = &response.1;
        let data = body.data.as_ref().expect("expected data in response");
        assert!(
            !data.acceptable,
            "1100 liabilities against 1000 collateral at min_ratio 1.0 should be rejected"
        );
    }

    // ============================================================================
    // POST /redeem/complete tests
    // ============================================================================

    #[tokio::test]
    async fn test_complete_redemption_invalid_hex() {
        // Test that invalid hex encoding returns 400
        let state = create_mock_app_state().await;

        let request = CompleteRedemptionRequest {
            redemption_id: "test-redemption-1".to_string(),
            issuer_pubkey: "not-hex!!!".to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            redeemed_amount: 1000,
            new_already_redeemed: None,

            denomination: String::new(),
        };

        let response =
            complete_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    #[tokio::test]
    async fn test_complete_redemption_wrong_length_pubkey() {
        // Test that wrong-length pubkey returns 400
        let state = create_mock_app_state().await;

        // 32 bytes instead of 33
        let wrong_length = "0101010101010101010101010101010101010101010101010101010101010101";

        let request = CompleteRedemptionRequest {
            redemption_id: "test-redemption-1".to_string(),
            issuer_pubkey: wrong_length.to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            redeemed_amount: 1000,
            new_already_redeemed: None,

            denomination: String::new(),
        };

        let response =
            complete_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    #[tokio::test]
    async fn test_complete_redemption_note_not_found() {
        // Test completing redemption for a non-existent note
        let state = create_mock_app_state().await;

        let request = CompleteRedemptionRequest {
            redemption_id: "test-redemption-1".to_string(),
            issuer_pubkey: "010101010101010101010101010101010101010101010101010101010101010101"
                .to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            redeemed_amount: 1000,
            new_already_redeemed: None,

            denomination: String::new(),
        };

        let response =
            complete_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        // Should fail because note doesn't exist
        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    // ============================================================================
    // GET /proof/redemption tests
    // ============================================================================

    #[tokio::test]
    async fn test_get_redemption_proof_invalid_hex() {
        // Test that invalid hex pubkey returns 400
        let state = create_mock_app_state().await;

        let mut params = std::collections::HashMap::new();
        params.insert("issuer_pubkey".to_string(), "not-hex!!!".to_string());
        params.insert(
            "recipient_pubkey".to_string(),
            "020202020202020202020202020202020202020202020202020202020202020202".to_string(),
        );

        let response =
            get_redemption_proof(axum::extract::State(state), axum::extract::Query(params)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    #[tokio::test]
    async fn test_get_redemption_proof_wrong_length() {
        // Test that wrong-length pubkey returns 400
        let state = create_mock_app_state().await;

        let mut params = std::collections::HashMap::new();
        // 32 bytes instead of 33
        params.insert(
            "issuer_pubkey".to_string(),
            "0101010101010101010101010101010101010101010101010101010101010101".to_string(),
        );
        params.insert(
            "recipient_pubkey".to_string(),
            "020202020202020202020202020202020202020202020202020202020202020202".to_string(),
        );

        let response =
            get_redemption_proof(axum::extract::State(state), axum::extract::Query(params)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    // ============================================================================
    // POST /tracker/signature tests
    // ============================================================================

    #[tokio::test]
    async fn test_request_tracker_signature_invalid_hex() {
        // Test that invalid hex pubkey returns 400
        let state = create_mock_app_state().await;

        let request = TrackerSignatureRequest {
            issuer_pubkey: "not-hex!!!".to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            total_debt: 1000,
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            request_tracker_signature(axum::extract::State(state), axum::extract::Json(request))
                .await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    #[tokio::test]
    async fn test_request_tracker_signature_wrong_length() {
        // Test that wrong-length pubkey returns 400
        let state = create_mock_app_state().await;

        // 32 bytes instead of 33
        let wrong_length = "0101010101010101010101010101010101010101010101010101010101010101";

        let request = TrackerSignatureRequest {
            issuer_pubkey: wrong_length.to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            total_debt: 1000,
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            request_tracker_signature(axum::extract::State(state), axum::extract::Json(request))
                .await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    #[tokio::test]
    async fn test_request_tracker_signature_valid_structure() {
        // Test that valid request structure is accepted (will fail at signing stage due to no secret key)
        let state = create_mock_app_state().await;

        // A stored note is required: the tracker signs server-authoritative values (S4).
        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (_recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let recipient_hex = hex::encode(recipient_pubkey);
        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &recipient_hex,
            1000,
            1000,
        )
        .await;

        // The acceptance-policy collateral lookup needs a tracked reserve for the
        // note's denomination; without one the handler fails closed (409) before
        // reaching the signing step (finding #4).
        add_tracker_reserve(&state, &issuer_hex, 10_000_000_000).await;

        let request = TrackerSignatureRequest {
            issuer_pubkey: issuer_hex,
            recipient_pubkey: recipient_hex,
            total_debt: 1000,
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            request_tracker_signature(axum::extract::State(state), axum::extract::Json(request))
                .await;

        // Without tracker_secret_key configured, it falls back to Ergo node API which will fail
        // in test environment. The request structure itself should be validated.
        let body = &response.1;
        if !body.success {
            let default_msg = "unknown".to_string();
            let error_msg = body.error.as_ref().unwrap_or(&default_msg);
            assert!(
                error_msg.contains("tracker")
                    || error_msg.contains("Tracker")
                    || error_msg.contains("sign")
                    || error_msg.contains("node"),
                "Expected tracker/signing-related error for valid request structure, got: {}",
                error_msg
            );
        }
    }

    #[tokio::test]
    async fn test_request_tracker_signature_emergency_flag() {
        // Test that emergency flag is accepted in request
        let state = create_mock_app_state().await;

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (_recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let recipient_hex = hex::encode(recipient_pubkey);
        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &recipient_hex,
            1000,
            1000,
        )
        .await;

        let request = TrackerSignatureRequest {
            issuer_pubkey: issuer_hex,
            recipient_pubkey: recipient_hex,
            total_debt: 1000,
            timestamp: 1234567890,
            emergency: true, // Emergency flag

            denomination: String::new(),
        };

        let response =
            request_tracker_signature(axum::extract::State(state), axum::extract::Json(request))
                .await;

        // The emergency flag should be accepted in the request structure
        let body = &response.1;
        if !body.success {
            let default_msg = "unknown".to_string();
            let error_msg = body.error.as_ref().unwrap_or(&default_msg);
            assert!(
                error_msg.contains("tracker")
                    || error_msg.contains("Tracker")
                    || error_msg.contains("sign")
                    || error_msg.contains("node"),
                "Expected tracker/signing-related error for valid request structure, got: {}",
                error_msg
            );
        }
    }

    /// Issue #15 S4: the tracker must not sign caller-chosen (issuer, recipient,
    /// totalDebt, timestamp) tuples. Requests for a note that does not exist are
    /// rejected with 404 instead of producing a signature over arbitrary values.
    #[tokio::test]
    async fn test_request_tracker_signature_no_note_returns_404() {
        let state = create_mock_app_state().await;

        let (_issuer_secret, issuer_pubkey) = generate_keypair();
        let (_recipient_secret, recipient_pubkey) = generate_keypair();

        let request = TrackerSignatureRequest {
            issuer_pubkey: hex::encode(issuer_pubkey),
            recipient_pubkey: hex::encode(recipient_pubkey),
            total_debt: 999_999_999, // caller-chosen value, must never be signed
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            request_tracker_signature(axum::extract::State(state), axum::extract::Json(request))
                .await;

        assert_eq!(response.0, StatusCode::NOT_FOUND);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    // ============================================================================
    // POST /redemption/prepare tests
    // ============================================================================

    #[tokio::test]
    async fn test_prepare_redemption_invalid_hex() {
        // Test that invalid hex pubkey returns 400
        let state = create_mock_app_state().await;

        let request = RedemptionPreparationRequest {
            issuer_pubkey: "not-hex!!!".to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            amount: 1000,
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    #[tokio::test]
    async fn test_prepare_redemption_wrong_length_pubkey() {
        // A decodable hex pubkey of the wrong length must be rejected with 400.
        let state = create_mock_app_state().await;

        // 32 bytes instead of 33
        let wrong_length = "0101010101010101010101010101010101010101010101010101010101010101";

        let request = RedemptionPreparationRequest {
            issuer_pubkey: wrong_length.to_string(),
            recipient_pubkey: "020202020202020202020202020202020202020202020202020202020202020202"
                .to_string(),
            amount: 1000,
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        // The handler decodes and length-checks both keys up front, so this is a
        // deterministic 400 with a specific message. Asserting the exact status and
        // message (rather than merely "not OK") means a regression that reintroduces a
        // 500 or a different failure path will be caught here.
        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        let msg = body.error.clone().unwrap_or_default();
        assert!(
            msg.contains("issuer_pubkey must be 33 bytes"),
            "expected issuer length error, got: {}",
            msg
        );
    }

    #[tokio::test]
    async fn test_prepare_redemption_valid_structure() {
        // Test that valid request structure is accepted (will fail at Ergo node API call)
        let state = create_mock_app_state().await;

        // A stored note is required: the tracker signs server-authoritative values (S4).
        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (_recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let recipient_hex = hex::encode(recipient_pubkey);
        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &recipient_hex,
            1000,
            1000,
        )
        .await;

        // The acceptance-policy collateral lookup needs a tracked reserve for the
        // note's denomination; without one the handler fails closed (409) before
        // reaching the signing step (finding #4).
        add_tracker_reserve(&state, &issuer_hex, 10_000_000_000).await;

        let request = RedemptionPreparationRequest {
            issuer_pubkey: issuer_hex,
            recipient_pubkey: recipient_hex,
            amount: 1000,
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        // Without Ergo node available, it will fail at the signing stage.
        // The request structure should be validated correctly.
        let body = &response.1;
        if !body.success {
            let default_msg = "unknown".to_string();
            let error_msg = body.error.as_ref().unwrap_or(&default_msg);
            assert!(
                error_msg.contains("tracker")
                    || error_msg.contains("Tracker")
                    || error_msg.contains("sign")
                    || error_msg.contains("node"),
                "Expected tracker/signing-related error for valid request structure, got: {}",
                error_msg
            );
        }
    }

    /// Issue #15 S4: /redemption/prepare must not fall back to caller-supplied
    /// amount/timestamp when no note exists — the request is rejected instead.
    #[tokio::test]
    async fn test_prepare_redemption_no_note_returns_404() {
        let state = create_mock_app_state().await;

        let (_issuer_secret, issuer_pubkey) = generate_keypair();
        let (_recipient_secret, recipient_pubkey) = generate_keypair();

        let request = RedemptionPreparationRequest {
            issuer_pubkey: hex::encode(issuer_pubkey),
            recipient_pubkey: hex::encode(recipient_pubkey),
            amount: 999_999_999, // caller-chosen value, must never be signed
            timestamp: 1234567890,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(
            response.0,
            StatusCode::NOT_FOUND,
            "unexpected error body: {:?}",
            response.1.error
        );
        let body = &response.1;
        assert!(!body.success);
        let msg = body.error.clone().unwrap_or_default();
        assert!(
            msg.contains("No note is recorded"),
            "expected note-not-found error, got: {}",
            msg
        );
    }

    // ============================================================================
    // Regression tests: short-but-valid hex must not panic
    // ============================================================================

    /// Regression test for the `&payload.issuer_pubkey[..8]` slice panic.
    ///
    /// The handler used to validate only that the pubkeys were *decodable* hex and then
    /// slice the first 8 characters to build a redemption ID. A well-formed hex string
    /// shorter than 8 characters (e.g. "aa", which decodes to 1 byte) passed that check
    /// and then panicked on the slice, aborting the request task.
    #[tokio::test]
    async fn test_prepare_redemption_short_hex_does_not_panic() {
        let state = create_mock_app_state().await;

        let request = RedemptionPreparationRequest {
            issuer_pubkey: "aa".to_string(),
            recipient_pubkey: "aa".to_string(),
            amount: 1000,
            timestamp: 0,
            emergency: false,

            denomination: String::new(),
        };

        // Must return a 400 rather than panicking.
        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    /// A short-but-valid-hex *recipient* key must not panic, even when the issuer key is
    /// valid and long enough for the old fixed-offset issuer slice to succeed.
    ///
    /// Note the recipient value must be well-formed hex: an odd-length string such as "0"
    /// would be rejected by the old decodability check *before* reaching the slice, so the
    /// test would pass without ever exercising the panic. "aa" decodes to one byte and
    /// therefore reaches the slice on the unfixed code.
    #[tokio::test]
    async fn test_prepare_redemption_short_recipient_does_not_panic() {
        let state = create_mock_app_state().await;

        let request = RedemptionPreparationRequest {
            issuer_pubkey: "010101010101010101010101010101010101010101010101010101010101010101"
                .to_string(),
            recipient_pubkey: "aa".to_string(),
            amount: 1000,
            timestamp: 0,
            emergency: false,

            denomination: String::new(),
        };

        // The issuer key is valid, so only the recipient length is at fault: expect the
        // recipient-specific message rather than the generic hex error.
        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        let msg = body.error.clone().unwrap_or_default();
        assert!(
            msg.contains("recipient_pubkey must be 33 bytes"),
            "expected recipient length error, got: {}",
            msg
        );
    }

    /// An empty string must not panic.
    #[tokio::test]
    async fn test_prepare_redemption_empty_pubkey_does_not_panic() {
        let state = create_mock_app_state().await;

        let request = RedemptionPreparationRequest {
            issuer_pubkey: String::new(),
            recipient_pubkey: String::new(),
            amount: 1000,
            timestamp: 0,
            emergency: false,

            denomination: String::new(),
        };

        let response =
            prepare_redemption(axum::extract::State(state), axum::extract::Json(request)).await;

        assert_eq!(response.0, StatusCode::BAD_REQUEST);
        let body = &response.1;
        assert!(!body.success);
        assert!(body.error.is_some());
    }

    // ============================================================================
    // Request/response model validation tests
    // ============================================================================

    #[tokio::test]
    async fn test_complete_redemption_request_deserialization() {
        // Test CompleteRedemptionRequest deserialization from JSON
        let json = r#"{
            "redemption_id": "redemption_test_123",
            "issuer_pubkey": "010101010101010101010101010101010101010101010101010101010101010101",
            "recipient_pubkey": "020202020202020202020202020202020202020202020202020202020202020202",
            "redeemed_amount": 500
        }"#;

        let request: CompleteRedemptionRequest = serde_json::from_str(json).unwrap();

        assert_eq!(request.redemption_id, "redemption_test_123");
        assert_eq!(
            request.issuer_pubkey,
            "010101010101010101010101010101010101010101010101010101010101010101"
        );
        assert_eq!(
            request.recipient_pubkey,
            "020202020202020202020202020202020202020202020202020202020202020202"
        );
        assert_eq!(request.redeemed_amount, 500);
    }

    #[tokio::test]
    async fn test_tracker_signature_request_deserialization() {
        // Test TrackerSignatureRequest deserialization from JSON
        let json = r#"{
            "issuer_pubkey": "010101010101010101010101010101010101010101010101010101010101010101",
            "recipient_pubkey": "020202020202020202020202020202020202020202020202020202020202020202",
            "total_debt": 10000,
            "timestamp": 1234567890,
            "emergency": true
        }"#;

        let request: TrackerSignatureRequest = serde_json::from_str(json).unwrap();

        assert_eq!(
            request.issuer_pubkey,
            "010101010101010101010101010101010101010101010101010101010101010101"
        );
        assert_eq!(
            request.recipient_pubkey,
            "020202020202020202020202020202020202020202020202020202020202020202"
        );
        assert_eq!(request.total_debt, 10000);
        assert_eq!(request.timestamp, 1234567890);
        assert!(request.emergency);
    }

    #[tokio::test]
    async fn test_redemption_preparation_request_deserialization() {
        // Test RedemptionPreparationRequest deserialization from JSON
        let json = r#"{
            "issuer_pubkey": "010101010101010101010101010101010101010101010101010101010101010101",
            "recipient_pubkey": "020202020202020202020202020202020202020202020202020202020202020202",
            "amount": 1000,
            "timestamp": 1234567890
        }"#;

        let request: RedemptionPreparationRequest = serde_json::from_str(json).unwrap();

        assert_eq!(
            request.issuer_pubkey,
            "010101010101010101010101010101010101010101010101010101010101010101"
        );
        assert_eq!(
            request.recipient_pubkey,
            "020202020202020202020202020202020202020202020202020202020202020202"
        );
        assert_eq!(request.amount, 1000);
        assert_eq!(request.timestamp, 1234567890);
    }

    // ------------------------------------------------------------------
    // POST /notes/exchange: cross-denomination triage
    // ------------------------------------------------------------------

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    }

    /// Build an N10 exchange request: both parties sign the domain-separated
    /// exchange message (pre-totals bound to the current edge state), and the
    /// issuer signs both edges' standard note messages at the new totals.
    #[allow(clippy::too_many_arguments)]
    fn exchange_request(
        issuer_secret: &[u8; 32],
        issuer_pubkey: &[u8; 33],
        recipient_secret: &[u8; 32],
        recipient_pubkey: &[u8; 33],
        from_denom: &basis_store::DenomKey,
        from_pre: u64,
        from_post: u64,
        to_denom: &basis_store::DenomKey,
        to_pre: u64,
        to_post: u64,
        ts: u64,
        nft: &[u8; 32],
    ) -> basis_server::models::ExchangeNotesRequest {
        let sign = |secret: &[u8; 32], msg: &[u8], pk: &[u8; 33]| {
            hex::encode(basis_store::schnorr::schnorr_sign(msg, secret, pk).unwrap())
        };
        let msg_from = basis_store::schnorr::signing_message(
            issuer_pubkey,
            recipient_pubkey,
            from_denom,
            from_post,
            ts,
            nft,
        );
        let msg_to = basis_store::schnorr::signing_message(
            issuer_pubkey,
            recipient_pubkey,
            to_denom,
            to_post,
            ts,
            nft,
        );
        let msg_x = basis_store::schnorr::exchange_signing_message(
            issuer_pubkey,
            recipient_pubkey,
            from_denom,
            from_pre,
            from_post,
            to_denom,
            to_pre,
            to_post,
            ts,
            nft,
        );
        basis_server::models::ExchangeNotesRequest {
            issuer_pubkey: hex::encode(issuer_pubkey),
            recipient_pubkey: hex::encode(recipient_pubkey),
            from_denomination: from_denom.denomination_id(),
            from_new_total: from_post,
            to_denomination: to_denom.denomination_id(),
            to_new_total: to_post,
            timestamp: ts,
            issuer_exchange_signature: sign(issuer_secret, &msg_x, issuer_pubkey),
            recipient_exchange_signature: sign(recipient_secret, &msg_x, recipient_pubkey),
            issuer_from_signature: sign(issuer_secret, &msg_from, issuer_pubkey),
            issuer_to_signature: sign(issuer_secret, &msg_to, issuer_pubkey),
        }
    }

    /// The exchange endpoint moves debt between two denominations of one
    /// (issuer, recipient) pair when both parties sign both edges
    /// (specs/ergo/multi_collateral_reserves.md §10).
    #[tokio::test]
    async fn test_exchange_notes_happy_path_and_consent_required() {
        let token_id = "a55b8735ed1a99e46c2c89f8994aacdf4b1109bdcf682f1e5b34479c6e392669";
        let mut state = create_mock_app_state().await;
        let mut config = (*state.config).clone();
        config.ergo.reserve_tokens.insert(
            token_id.to_string(),
            basis_server::config::ReserveTokenConfig {
                symbol: "USE".to_string(),
                decimals: 3,
                min_collateralization_ratio: None,
            },
        );
        state.config = std::sync::Arc::new(config);

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let recipient_hex = hex::encode(recipient_pubkey);
        let nft = [0x42u8; 32];

        // Add an ERG note (100) and a USE note (50) for the pair.
        let add_note = |denom: basis_store::DenomKey, amount: u64, ts: u64| {
            let state = state.clone();
            async move {
                let note = basis_store::IouNote::create_and_sign(
                    recipient_pubkey,
                    amount,
                    ts,
                    &issuer_secret,
                    &nft,
                    denom,
                )
                .unwrap();
                let (tx, rx) = tokio::sync::oneshot::channel();
                state
                    .tx
                    .send(TrackerCommand::AddNote {
                        issuer_pubkey,
                        note,
                        response_tx: tx,
                    })
                    .await
                    .unwrap();
                rx.await.unwrap().unwrap();
            }
        };
        add_note(basis_store::DenomKey::Erg, 100, 1000).await;
        add_note(
            basis_store::DenomKey::Token(hex::decode(token_id).unwrap().try_into().unwrap()),
            50,
            1001,
        )
        .await;

        // Issue #17: exchanges require exactly one tracked from-denomination
        // reserve — phase 2 observes its box on-chain before applying the
        // to-edge increase.
        add_tracker_reserve(&state, &issuer_hex, 500_000_000).await;

        // Exchange 30 ERG -> 90 USE: from-edge 100 -> 70, to-edge 50 -> 140.
        // Both parties sign the domain-separated exchange message binding the
        // current totals as pre-totals (N10); the issuer signs both edges' new
        // note messages.
        let ts = basis_store::exchange_timestamp(now_ms());
        let erg = basis_store::DenomKey::Erg;
        let tok = basis_store::DenomKey::Token(hex::decode(token_id).unwrap().try_into().unwrap());

        // Creditor consent is required: the recipient's exchange signature
        // replaced by the issuer's own is rejected and nothing moves.
        let mut bad_request = exchange_request(
            &issuer_secret,
            &issuer_pubkey,
            &recipient_secret,
            &recipient_pubkey,
            &erg,
            100,
            70,
            &tok,
            50,
            140,
            ts,
            &nft,
        );
        bad_request.recipient_exchange_signature = bad_request.issuer_exchange_signature.clone();
        let (status, body) = basis_server::api::exchange_notes(
            axum::extract::State(state.clone()),
            axum::extract::Json(bad_request),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(!body.success);

        let request = exchange_request(
            &issuer_secret,
            &issuer_pubkey,
            &recipient_secret,
            &recipient_pubkey,
            &erg,
            100,
            70,
            &tok,
            50,
            140,
            ts,
            &nft,
        );

        let (status, body) = basis_server::api::exchange_notes(
            axum::extract::State(state.clone()),
            axum::extract::Json(request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "exchange failed: {:?}", body.error);
        let data = body.data.as_ref().expect("response data");
        assert!(data.exchanged);
        assert_eq!(data.from_new_total, 70);
        assert_eq!(data.to_new_total, 140);
        // Two-phase exchange (issue #17): only the from-edge decrease applied;
        // the to-edge increase is staged.
        assert_eq!(data.to_edge_status, "pending");

        // The to-edge total is unchanged until the decrease commits.
        let (tx, rx) = tokio::sync::oneshot::channel();
        state
            .tx
            .send(TrackerCommand::GetNoteByIssuerAndRecipient {
                issuer_pubkey,
                recipient_pubkey,
                denomination: tok,
                response_tx: tx,
            })
            .await
            .unwrap();
        let to_note = rx.await.unwrap().unwrap().expect("to-edge note");
        assert_eq!(
            to_note.amount_collected, 50,
            "to-edge increase must stay staged until the decrease is confirmed"
        );

        // The staged exchange is observable via /exchanges/pending.
        let (status, body) = basis_server::api::list_pending_exchanges(
            axum::extract::State(state.clone()),
            axum::extract::Query(basis_server::api::PendingExchangesQuery {
                issuer_pubkey: Some(issuer_hex.clone()),
                recipient_pubkey: Some(recipient_hex.clone()),
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let pending = body.data.as_ref().expect("pending exchanges");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].status, "staged");
        assert_eq!(pending[0].from_new_total, 70);
        assert_eq!(pending[0].to_new_total, 140);
        assert_eq!(pending[0].to_amount, 90);
        assert_eq!(pending[0].cancel_reason, None);
    }

    // ============================================================================
    // POST /notes/exchange: the acceptance policy is evaluated inside the
    // tracker thread against the pre-mutation state, atomically with the
    // mutation (finding #8). A store-path rejection surfaces as
    // `NoteError::AcceptancePolicy` in the response.
    // ============================================================================

    /// Shared setup for the exchange acceptance tests: a state serving `token_id`
    /// with a collateralization predicate attached.
    async fn exchange_state_with_predicate(
        token_id: &str,
        min_ratio: f64,
    ) -> basis_server::AppState {
        let mut state = create_mock_app_state().await;
        let mut config = (*state.config).clone();
        config.ergo.reserve_tokens.insert(
            token_id.to_string(),
            basis_server::config::ReserveTokenConfig {
                symbol: "USE".to_string(),
                decimals: 3,
                min_collateralization_ratio: None,
            },
        );
        state.config = std::sync::Arc::new(config);
        state.acceptance_predicate = basis_server::acceptance::builder::build_predicate_tree(
            collateral_acceptance(min_ratio),
        )
        .unwrap()
        .map(std::sync::Arc::from);
        state
    }

    #[tokio::test]
    async fn test_exchange_rejected_by_acceptance_policy_atomically() {
        let token_id = "a55b8735ed1a99e46c2c89f8994aacdf4b1109bdcf682f1e5b34479c6e392669";
        let state = exchange_state_with_predicate(token_id, 1.0).await;

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let _recipient_hex = hex::encode(recipient_pubkey);
        let nft = [0x42u8; 32];
        let tok = basis_store::DenomKey::Token(hex::decode(token_id).unwrap().try_into().unwrap());

        let add_note = |denom: basis_store::DenomKey, amount: u64, ts: u64| {
            let state = state.clone();
            async move {
                let note = basis_store::IouNote::create_and_sign(
                    recipient_pubkey,
                    amount,
                    ts,
                    &issuer_secret,
                    &nft,
                    denom,
                )
                .unwrap();
                let (tx, rx) = tokio::sync::oneshot::channel();
                state
                    .tx
                    .send(TrackerCommand::AddNote {
                        issuer_pubkey,
                        note,
                        response_tx: tx,
                    })
                    .await
                    .unwrap();
                rx.await.unwrap().unwrap();
            }
        };
        add_note(basis_store::DenomKey::Erg, 100, 1000).await;
        add_note(tok, 50, 1001).await;

        // Only an ERG reserve exists (huge): the policy must evaluate the
        // TARGET denomination and reject — cross-currency collateral must not
        // satisfy the token edge (finding #4 semantics, #8 wiring).
        add_tracker_reserve(&state, &issuer_hex, 10_000_000_000).await;

        let ts = basis_store::exchange_timestamp(now_ms());
        let erg = basis_store::DenomKey::Erg;
        let request = exchange_request(
            &issuer_secret,
            &issuer_pubkey,
            &recipient_secret,
            &recipient_pubkey,
            &erg,
            100,
            70,
            &tok,
            50,
            140,
            ts,
            &nft,
        );

        let (status, body) = basis_server::api::exchange_notes(
            axum::extract::State(state.clone()),
            axum::extract::Json(request),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body: {:?}", body.error);
        let error = body.error.as_deref().unwrap_or("");
        assert!(
            error.contains("AcceptancePolicy"),
            "a store-path rejection must surface as NoteError::AcceptancePolicy, got: {}",
            error
        );

        // The rejection was atomic: nothing moved.
        let (tx, rx) = tokio::sync::oneshot::channel();
        state
            .tx
            .send(TrackerCommand::GetNoteByIssuerAndRecipient {
                issuer_pubkey,
                recipient_pubkey,
                denomination: tok,
                response_tx: tx,
            })
            .await
            .unwrap();
        let note = rx.await.unwrap().unwrap().expect("token note still stored");
        assert_eq!(note.amount_collected, 50, "rejection must not mutate");
    }

    #[tokio::test]
    async fn test_exchange_accepted_when_target_reserve_satisfies_policy() {
        let token_id = "a55b8735ed1a99e46c2c89f8994aacdf4b1109bdcf682f1e5b34479c6e392669";
        let state = exchange_state_with_predicate(token_id, 1.0).await;

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let _recipient_hex = hex::encode(recipient_pubkey);
        let nft = [0x42u8; 32];
        let tok = basis_store::DenomKey::Token(hex::decode(token_id).unwrap().try_into().unwrap());

        let add_note = |denom: basis_store::DenomKey, amount: u64, ts: u64| {
            let state = state.clone();
            async move {
                let note = basis_store::IouNote::create_and_sign(
                    recipient_pubkey,
                    amount,
                    ts,
                    &issuer_secret,
                    &nft,
                    denom,
                )
                .unwrap();
                let (tx, rx) = tokio::sync::oneshot::channel();
                state
                    .tx
                    .send(TrackerCommand::AddNote {
                        issuer_pubkey,
                        note,
                        response_tx: tx,
                    })
                    .await
                    .unwrap();
                rx.await.unwrap().unwrap();
            }
        };
        add_note(basis_store::DenomKey::Erg, 100, 1000).await;
        add_note(tok, 50, 1001).await;

        // A token reserve covering the post-exchange token debt (140): the
        // predicate must accept (200/140 = 1.43 >= 1.0, in token units).
        state
            .reserve_tracker
            .lock()
            .await
            .update_reserve(basis_store::reserve_tracker::ExtendedReserveInfo {
                base_info: basis_store::ReserveInfo {
                    collateral_amount: 200,
                    last_updated_height: 0,
                    contract_address: "test".to_string(),
                    tracker_nft_id: "test".to_string(),
                    refund_initiation_height: 0,
                    reserve_token_id: token_id.to_string(),
                },
                total_debt: 0,
                box_id: "box_tok".to_string(),
                owner_pubkey: issuer_hex.clone(),
                last_updated_timestamp: 0,
            })
            .unwrap();
        // Issue #17: the from-denomination (ERG) reserve must also be tracked —
        // phase 2 observes its box on-chain before applying the staged increase.
        add_tracker_reserve(&state, &issuer_hex, 500_000_000).await;

        let ts = basis_store::exchange_timestamp(now_ms());
        let erg = basis_store::DenomKey::Erg;
        let request = exchange_request(
            &issuer_secret,
            &issuer_pubkey,
            &recipient_secret,
            &recipient_pubkey,
            &erg,
            100,
            70,
            &tok,
            50,
            140,
            ts,
            &nft,
        );

        let (status, body) = basis_server::api::exchange_notes(
            axum::extract::State(state),
            axum::extract::Json(request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "body: {:?}", body.error);
        let data = body.data.as_ref().expect("response data");
        assert_eq!(data.to_new_total, 140);
        assert_eq!(data.to_edge_status, "pending");
    }

    /// The pair's total in `denomination`, if the edge exists.
    async fn edge_total(
        state: &AppState,
        issuer_pubkey: [u8; 33],
        recipient_pubkey: [u8; 33],
        denomination: basis_store::DenomKey,
    ) -> Option<u64> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        state
            .tx
            .send(TrackerCommand::GetNoteByIssuerAndRecipient {
                issuer_pubkey,
                recipient_pubkey,
                denomination,
                response_tx: tx,
            })
            .await
            .unwrap();
        rx.await.unwrap().unwrap().map(|note| note.amount_collected)
    }

    /// The issuer's to-edge signature in POST /notes/exchange is a standard
    /// note message (it becomes the stored to-edge note's signature). POST
    /// /notes must refuse it: it would apply the to-edge increase before the
    /// from-edge decrease is committed (issue #17). Exchanges use timestamps
    /// ending in 995 ms, which POST /notes refuses.
    #[tokio::test]
    async fn post_notes_refuses_the_to_edge_note_of_a_staged_exchange() {
        let token_id = "a55b8735ed1a99e46c2c89f8994aacdf4b1109bdcf682f1e5b34479c6e392669";
        let mut state = create_mock_app_state().await;
        let mut config = (*state.config).clone();
        config.ergo.reserve_tokens.insert(
            token_id.to_string(),
            basis_server::config::ReserveTokenConfig {
                symbol: "USE".to_string(),
                decimals: 3,
                min_collateralization_ratio: None,
            },
        );
        // The notes are bound to this tracker's NFT id, which POST /notes checks.
        let nft_hex = config
            .ergo
            .tracker_nft_id
            .clone()
            .expect("the mock tracker has an NFT id");
        state.config = std::sync::Arc::new(config);
        let nft: [u8; 32] = hex::decode(&nft_hex).unwrap().try_into().unwrap();

        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let erg = basis_store::DenomKey::Erg;
        let tok = basis_store::DenomKey::Token(hex::decode(token_id).unwrap().try_into().unwrap());
        for (denom, amount, ts) in [(erg, 100u64, 1000u64), (tok, 50, 1001)] {
            let note = basis_store::IouNote::create_and_sign(
                recipient_pubkey,
                amount,
                ts,
                &issuer_secret,
                &nft,
                denom,
            )
            .unwrap();
            let (tx, rx) = tokio::sync::oneshot::channel();
            state
                .tx
                .send(TrackerCommand::AddNote {
                    issuer_pubkey,
                    note,
                    response_tx: tx,
                })
                .await
                .unwrap();
            rx.await.unwrap().unwrap();
        }
        add_tracker_reserve(&state, &issuer_hex, 500_000_000).await;

        // Exchange 30 ERG -> 90 USE: from-edge 100 -> 70, to-edge 50 -> 140.
        let exchange_at = |ts: u64| {
            exchange_request(
                &issuer_secret,
                &issuer_pubkey,
                &recipient_secret,
                &recipient_pubkey,
                &erg,
                100,
                70,
                &tok,
                50,
                140,
                ts,
                &nft,
            )
        };
        let slot = basis_store::exchange_timestamp(now_ms());

        // A validly signed exchange whose timestamp does not end in 995 ms is refused.
        let (status, body) = basis_server::api::exchange_notes(
            axum::extract::State(state.clone()),
            axum::extract::Json(exchange_at(slot - basis_store::EXCHANGE_TS_MS)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body.error.as_deref().unwrap_or("").contains("995 ms"),
            "{:?}",
            body.error
        );

        // At `slot` the exchange is staged: the USE increase waits for phase 2.
        let request = exchange_at(slot);
        let issuer_to_signature = request.issuer_to_signature.clone();
        let (status, body) = basis_server::api::exchange_notes(
            axum::extract::State(state.clone()),
            axum::extract::Json(request),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "exchange failed: {:?}", body.error);
        assert_eq!(body.data.as_ref().unwrap().to_edge_status, "pending");
        assert_eq!(
            edge_total(&state, issuer_pubkey, recipient_pubkey, tok).await,
            Some(50)
        );

        // The creditor submits the issuer's to-edge signature as an ordinary note.
        let (status, body) = basis_server::api::create_note(
            axum::extract::State(state.clone()),
            axum::extract::Json(basis_server::models::CreateNoteRequest {
                recipient_pubkey: hex::encode(recipient_pubkey),
                amount: 140,
                timestamp: slot,
                signature: issuer_to_signature,
                issuer_pubkey: issuer_hex,
                tracker_nft_id: nft_hex,
                denomination: format!("token:{}", token_id),
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body.error.as_deref().unwrap_or("").contains("995 ms"),
            "{:?}",
            body.error
        );
        assert_eq!(
            edge_total(&state, issuer_pubkey, recipient_pubkey, tok).await,
            Some(50)
        );
    }

    // ============================================================================
    // N17: /redemption/build fee-input validation (redeemer-funded fees)
    //
    // The redeemer funds the miner fee with their own P2PK boxes; the tracker
    // pays and signs nothing. The server must reject builds whose fee inputs
    // are missing, duplicated, the reserve box itself, unknown/spent on-chain,
    // token-bearing, not the recipient's P2PK, or too small.
    // ============================================================================

    /// A fee box the routing mock node should serve. By default it carries the
    /// recipient's P2PK tree and no tokens (an honestly-funded fee input);
    /// tests override `assets`/`foreign_tree` to exercise rejections.
    struct FeeBox {
        id: String,
        value: u64,
        assets: &'static str,
        foreign_tree: Option<String>,
    }

    fn fee_box(id: &str, value: u64) -> FeeBox {
        FeeBox {
            id: id.to_string(),
            value,
            assets: "[]",
            foreign_tree: None,
        }
    }

    /// P2PK ErgoTree (hex) of a compressed public key (hex).
    fn p2pk_tree(pubkey_hex: &str) -> String {
        let address = basis_offchain::ergo_tx::pubkey_to_address(pubkey_hex).unwrap();
        basis_offchain::ergo_tx::address_to_ergo_tree(&address).unwrap()
    }

    /// Mock Ergo node that routes by request path: serves `GET /info` (height)
    /// and `GET /utxo/byId/{id}` from a per-id box map. Unknown paths and
    /// unknown box ids get a 404 — the fee-validation tests never reach the
    /// binary/header endpoints.
    async fn spawn_routing_mock_node(boxes: Vec<(String, String)>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock node");
        let addr = listener.local_addr().unwrap();
        let boxes: std::sync::Arc<std::collections::HashMap<String, String>> =
            std::sync::Arc::new(boxes.into_iter().collect());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = match listener.accept().await {
                    Ok(s) => s,
                    Err(_) => return,
                };
                let boxes = boxes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = match socket.read(&mut buf).await {
                        Ok(n) => n,
                        Err(_) => return,
                    };
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let path = request
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("");
                    let (status, body) = if path == "/info" {
                        ("200 OK", "{\"fullHeight\":1000}".to_string())
                    } else if let Some(id) = path.strip_prefix("/utxo/byId/") {
                        match boxes.get(id) {
                            Some(b) => ("200 OK", b.clone()),
                            None => ("404 Not Found", "{\"error\":\"not found\"}".to_string()),
                        }
                    } else {
                        ("404 Not Found", "{\"error\":\"not found\"}".to_string())
                    };
                    let response = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{}", addr)
    }

    fn mock_box_json(box_id: &str, value: u64, ergo_tree: &str, assets: &str) -> String {
        format!(
            "{{\"boxId\":\"{box_id}\",\"value\":{value},\"ergoTree\":\"{ergo_tree}\",\"assets\":{assets},\"additionalRegisters\":{{}}}}"
        )
    }

    /// Promote every local note to the committed on-chain state, the sequence
    /// the tracker box updater runs (prepare -> mark pending -> confirm), so
    /// the committed tracker lookup proof exists (issue #15 S6 gate).
    async fn commit_pending_notes(state: &AppState) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        state
            .tx
            .send(TrackerCommand::PrepareTrackerUpdate { response_tx: tx })
            .await
            .unwrap();
        let digest = rx.await.unwrap().unwrap();

        let (tx, rx) = tokio::sync::oneshot::channel();
        state
            .tx
            .send(TrackerCommand::MarkNotesPending {
                digest,
                tx_id: "test_update_tx".to_string(),
                submitted_height: 1,
                response_tx: tx,
            })
            .await
            .unwrap();
        rx.await.unwrap().unwrap();

        let (tx, rx) = tokio::sync::oneshot::channel();
        state
            .tx
            .send(TrackerCommand::ConfirmPendingNotes {
                digest,
                box_id: "tracker_box_test".to_string(),
                height: 1,
                response_tx: tx,
            })
            .await
            .unwrap();
        rx.await.unwrap().unwrap();
    }

    /// State with one committed ERG note and one reserve, backed by a routing
    /// mock node serving the reserve box plus the given fee boxes. Returns
    /// (state, issuer hex, recipient hex, reserve box id).
    async fn fee_build_state(fee_boxes: Vec<FeeBox>) -> (AppState, String, String, String) {
        let (issuer_secret, issuer_pubkey) = generate_keypair();
        let (_recipient_secret, recipient_pubkey) = generate_keypair();
        let issuer_hex = hex::encode(issuer_pubkey);
        let recipient_hex = hex::encode(recipient_pubkey);
        let reserve_box_id = format!("box_{issuer_hex}");

        let recipient_tree = p2pk_tree(&recipient_hex);
        let reserve_json = format!(
            "{{\"boxId\":\"{reserve_box_id}\",\"value\":10000000000,\"ergoTree\":\"00\",\"assets\":[],\"additionalRegisters\":{{\"R5\":\"{}\"}}}}",
            reserve_r5_matching_tracker()
        );
        let mut boxes = vec![(reserve_box_id.clone(), reserve_json)];
        for spec in fee_boxes {
            let tree = spec.foreign_tree.unwrap_or_else(|| recipient_tree.clone());
            boxes.push((
                spec.id.clone(),
                mock_box_json(&spec.id, spec.value, &tree, spec.assets),
            ));
        }
        let node_url = spawn_routing_mock_node(boxes).await;
        let state = create_mock_app_state_with_options(
            basis_server::acceptance::config::AcceptanceConfig::empty(),
            true,
            &node_url,
        )
        .await;

        add_test_note(
            &state,
            &issuer_secret,
            &issuer_hex,
            &recipient_hex,
            1_000_000,
            1000,
        )
        .await;
        commit_pending_notes(&state).await;
        add_test_reserve(&state, &issuer_hex, 10_000_000_000).await;
        (state, issuer_hex, recipient_hex, reserve_box_id)
    }

    /// Emergency build request: skips the tracker-secret signing step and the
    /// acceptance-policy check, so the test reaches fee-input validation with
    /// no tracker secret configured.
    fn fee_build_request(
        issuer_hex: &str,
        recipient_hex: &str,
        fee_box_ids: Vec<String>,
    ) -> RedemptionBuildRequest {
        RedemptionBuildRequest {
            issuer_pubkey: issuer_hex.to_string(),
            recipient_pubkey: recipient_hex.to_string(),
            amount: 1_000,
            timestamp: 1000,
            issuer_signature: "01".repeat(65),
            emergency: true,
            tracker_box_id: Some("aa".repeat(32)),
            change_address: None,
            denomination: String::new(),
            fee_box_ids,
        }
    }

    async fn assert_fee_rejection(state: AppState, request: RedemptionBuildRequest, needle: &str) {
        let (status, body) =
            build_redemption(axum::extract::State(state), axum::extract::Json(request)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "body: {:?}", body);
        let error = body.error.as_deref().unwrap_or("");
        assert!(error.contains(needle), "expected '{needle}' in: {error}");
    }

    #[tokio::test]
    async fn build_redemption_rejects_empty_fee_box_ids() {
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec![]),
            "fee_box_ids must list at least one",
        )
        .await;
    }

    #[tokio::test]
    async fn build_redemption_rejects_reserve_box_as_fee_input() {
        let (state, issuer_hex, recipient_hex, reserve_box_id) = fee_build_state(vec![]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec![reserve_box_id]),
            "must not include the reserve box",
        )
        .await;
    }

    #[tokio::test]
    async fn build_redemption_rejects_unknown_fee_box() {
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec!["ff".repeat(32)]),
            "not an unspent chain box",
        )
        .await;
    }

    #[tokio::test]
    async fn build_redemption_rejects_token_bearing_fee_box() {
        let spec = FeeBox {
            assets: "[{\"tokenId\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\",\"amount\":1}]",
            ..fee_box("ee".repeat(32).as_str(), 2_000_000)
        };
        let id = spec.id.clone();
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![spec]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec![id]),
            "carries tokens",
        )
        .await;
    }

    #[tokio::test]
    async fn build_redemption_rejects_fee_box_not_owned_by_recipient() {
        let (_, other_pubkey) = generate_keypair();
        let spec = FeeBox {
            foreign_tree: Some(p2pk_tree(&hex::encode(other_pubkey))),
            ..fee_box("ee".repeat(32).as_str(), 2_000_000)
        };
        let id = spec.id.clone();
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![spec]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec![id]),
            "not a P2PK box of the recipient",
        )
        .await;
    }

    #[tokio::test]
    async fn build_redemption_rejects_insufficient_fee_total() {
        // Configured fee is 1_000_000 nanoERG; a 500_000 box cannot cover it.
        let spec = fee_box("ee".repeat(32).as_str(), 500_000);
        let id = spec.id.clone();
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![spec]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec![id]),
            "fee boxes total",
        )
        .await;
    }

    #[tokio::test]
    async fn build_redemption_rejects_duplicate_fee_box_ids() {
        let spec = fee_box("ee".repeat(32).as_str(), 2_000_000);
        let id = spec.id.clone();
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![spec]).await;
        assert_fee_rejection(
            state,
            fee_build_request(&issuer_hex, &recipient_hex, vec![id.clone(), id]),
            "duplicate fee box id",
        )
        .await;
    }

    /// A well-formed fee input passes validation; the build then fails later on
    /// the deliberately unparseable test reserve contract address, proving the
    /// request got past every fee-input check.
    #[tokio::test]
    async fn build_redemption_accepts_valid_fee_boxes() {
        let spec = fee_box("ee".repeat(32).as_str(), 2_000_000);
        let id = spec.id.clone();
        let (state, issuer_hex, recipient_hex, _) = fee_build_state(vec![spec]).await;
        let (status, body) = build_redemption(
            axum::extract::State(state),
            axum::extract::Json(fee_build_request(&issuer_hex, &recipient_hex, vec![id])),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "body: {:?}",
            body
        );
        let error = body.error.as_deref().unwrap_or("");
        assert!(
            error.contains("reserve contract P2S"),
            "expected to fail past fee validation, got: {error}"
        );
    }
}
