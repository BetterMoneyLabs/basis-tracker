//! Core data structures for Basis tracker

#[cfg(test)]
pub mod avl_queries_tests;
pub mod avl_tree;

pub mod contract_compiler;
#[cfg(test)]
pub mod cross_validation_tests;
pub mod cross_verification;
pub mod ergo_scanner;
pub mod http;
pub mod persistence;
pub mod redemption;
#[cfg(test)]
pub mod redemption_blockchain_tests;
#[cfg(test)]
pub mod redemption_simple_tests;
pub mod reserve_tracker;
#[cfg(test)]
mod review_regression_tests;
pub mod scala_test_vectors;
pub mod schnorr;
pub mod schnorr_test_vectors;
pub mod schnorr_tests;
#[cfg(test)]
pub mod simple_integration_tests;
pub mod tests;
pub mod tracker_scanner;
pub mod transaction_builder;

// Test modules
#[cfg(test)]
pub mod basis_spec_tests;
#[cfg(test)]
pub mod basis_token_spec_tests;
#[cfg(test)]
pub mod cross_verification_tests;
#[cfg(test)]
pub mod property_tests;
#[cfg(test)]
pub mod real_scanner_integration_tests;
#[cfg(test)]
pub mod reserve_tracking_test;
#[cfg(test)]
pub mod test_helpers;
#[cfg(test)]
pub mod tracker_scanner_test;

use basis_core::impls::SchnorrVerifier;
use basis_core::traits::SignatureVerifier;
use std::path::Path;

/// Public key type (Secp256k1)
pub type PubKey = [u8; 33];

/// Signature type (Secp256k1) - following chaincash-rs format: 33 bytes a + 32 bytes z
pub type Signature = [u8; 65];

/// IOU Note representing debt from A to B
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IouNote {
    /// Recipient's public key
    pub recipient_pubkey: PubKey,
    /// Total amount ever collected (cumulative debt)
    pub amount_collected: u64,
    /// Total amount ever redeemed
    pub amount_redeemed: u64,
    /// Timestamp of latest payment/update
    pub timestamp: u64,
    /// Signature from issuer (A)
    pub signature: Signature,
    /// Tracker NFT ID this note is bound to (32 bytes). Part of the signed message,
    /// so the note is only redeemable under this tracker (issue #15 C3).
    pub tracker_nft_id: [u8; 32],
    /// Denomination of the debt (ERG or a specific token). Part of the debt-tree
    /// key derivation, so one (issuer, recipient) pair can hold an independent
    /// debt per denomination (specs/ergo/multi_collateral_reserves.md).
    pub denomination: DenomKey,
}

/// Tracker state commitment
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerState {
    /// AVL+ tree root digest of all notes (32 bytes label + 1 byte height)
    pub avl_root_digest: [u8; 33],
    /// Block height of last on-chain commitment
    pub last_commit_height: u64,
    /// Timestamp of last state update
    pub last_update_timestamp: u64,
}

/// Confirmation status of a note relative to the on-chain tracker box commitment.
///
/// A note is only redeemable when its `totalDebt` is committed in the confirmed
/// on-chain tracker box R5 (i.e. `Confirmed`). Notes that are only in the local
/// tracker tree (`LocalOnly`) or in a submitted-but-unconfirmed update transaction
/// (`Pending`) cannot be redeemed yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteConfirmationStatus {
    /// Present only in the local tracker tree, not yet submitted on-chain.
    LocalOnly,
    /// Included in a tracker box update transaction that has been submitted but
    /// not yet confirmed on-chain.
    Pending,
    /// Committed in the latest confirmed on-chain tracker box R5.
    Confirmed,
}

/// Cached confirmation record for a single note, keyed by
/// `blake2b256(issuer_pubkey || recipient_pubkey)`.
///
/// The record tracks the note's value at each commitment level so that clients
/// can determine exactly how much is redeemable right now (the confirmed value)
/// versus how much is only known locally or is still in flight.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NoteConfirmation {
    /// Current confirmation status of the note.
    pub status: NoteConfirmationStatus,
    /// The `totalDebt` value committed in the latest confirmed on-chain tracker
    /// box R5. `None` if the note has never been confirmed on-chain. This is the
    /// maximum amount the contract will accept for redemption.
    pub confirmed_total_debt: Option<u64>,
    /// The `totalDebt` value included in the currently in-flight tracker box
    /// update transaction. `None` if the note is not part of a pending update.
    pub pending_total_debt: Option<u64>,
    /// Box ID of the confirmed tracker box that committed `confirmed_total_debt`.
    pub confirmed_box_id: Option<String>,
    /// Height at which the confirmed tracker box was observed.
    pub confirmed_height: Option<u64>,
    /// Transaction ID of the in-flight tracker box update that covers this note.
    pub pending_tx_id: Option<String>,
}

impl NoteConfirmation {
    /// Create a fresh record for a note that exists only in the local tree.
    pub fn local_only() -> Self {
        Self {
            status: NoteConfirmationStatus::LocalOnly,
            confirmed_total_debt: None,
            pending_total_debt: None,
            confirmed_box_id: None,
            confirmed_height: None,
            pending_tx_id: None,
        }
    }

    /// Returns true when the note has a confirmed value that exceeds the
    /// `already_redeemed` amount, i.e. there is something left to redeem.
    pub fn is_redeemable(&self, already_redeemed: u64) -> bool {
        self.confirmed_total_debt
            .map(|debt| debt > already_redeemed)
            .unwrap_or(false)
    }

    /// Returns the amount that can be redeemed right now:
    /// `max(0, confirmed_total_debt - already_redeemed)`.
    pub fn redeemable_amount(&self, already_redeemed: u64) -> u64 {
        self.confirmed_total_debt
            .map(|debt| debt.saturating_sub(already_redeemed))
            .unwrap_or(0)
    }
}

impl Default for NoteConfirmation {
    fn default() -> Self {
        Self::local_only()
    }
}

/// Note key (32 bytes) used to index confirmation records.
pub type NoteKeyBytes = [u8; 32];

/// Snapshot of the tracker AVL tree behind one root digest: every
/// (key, totalDebt) pair in first-insertion order.
///
/// AVL+ tree shape depends on the order keys were first inserted, so the
/// tree behind a digest can only be reproduced from this ordered content.
/// The tracker box updater pins a snapshot when it submits an update
/// transaction; once that transaction confirms, the snapshot becomes the
/// committed state redemption proofs are generated from. Persisted so
/// committed proofs survive a restart (issue #15 follow-up N2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TreeSnapshot {
    /// AVL root digest of the tree this snapshot was taken from.
    #[serde(with = "serde_digest_33")]
    pub digest: [u8; 33],
    /// Every (key, totalDebt) pair in the tree, in first-insertion order.
    pub entries: Vec<(NoteKeyBytes, u64)>,
}

/// Hex codec for the 33-byte digest (serde's array impls stop at 32).
mod serde_digest_33 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(digest: &[u8; 33], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(digest))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 33], D::Error> {
        let s = String::deserialize(d)?;
        let bytes = hex::decode(&s).map_err(serde::de::Error::custom)?;
        bytes
            .try_into()
            .map_err(|_| serde::de::Error::custom("tracker digest must be 33 bytes"))
    }
}

/// How many recent live-tree snapshots are kept for digest lookup (N2).
/// The updater marks notes pending right after submitting, so the digest it
/// needs is always among the last few; the pinned pending/committed
/// snapshots are held separately and never evicted.
const MAX_RECENT_TREE_SNAPSHOTS: usize = 8;

/// Reserve information for a public key
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ReserveInfo {
    /// On-chain collateral amount (ERG nanoERG for ERG reserves, raw token units for token reserves)
    pub collateral_amount: u64,
    /// Last known block height
    pub last_updated_height: u64,
    /// Reserve contract address
    pub contract_address: String,
    /// Tracker NFT ID from R6 register (hex-encoded serialized SColl(SByte) format following byte_array_register_serialization.md spec)
    pub tracker_nft_id: String,
    /// Refund initiation height from R7 register (0 if no refund pending)
    #[serde(default)]
    pub refund_initiation_height: u64,
    /// Reserve token ID (hex-encoded) for token-backed reserves, or empty for ERG reserves.
    #[serde(default)]
    pub reserve_token_id: String,
}

/// Tracker box information for state commitment boxes
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TrackerBoxInfo {
    /// Box ID (hex encoded)
    pub box_id: String,
    /// Tracker public key (hex encoded, from R4)
    pub tracker_pubkey: String,
    /// State commitment hash (hex encoded, from R5)
    pub state_commitment: String,
    /// Last verified height (from R6)
    pub last_verified_height: u64,
    /// Box value in nanoERG
    pub value: u64,
    /// Creation height
    pub creation_height: u64,
    /// Tracker NFT ID (hex encoded)
    pub tracker_nft_id: String,
}

/// Proof for a specific note against tracker state
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteProof {
    /// The IOU note being proven
    pub note: IouNote,
    /// AVL tree proof bytes
    pub avl_proof: Vec<u8>,
    /// Operations performed to generate the proof
    pub operations: Vec<u8>,
}

/// Tracker lookup proof for context var #8 in redemption transactions
/// Proves that totalDebt exists in the tracker's AVL tree at key hash(ownerKey||receiverKey)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackerLookupProof {
    /// The AVL tree key: blake2b256(ownerKey || receiverKey) (32 bytes)
    pub key: Vec<u8>,
    /// The value: totalDebt as 8-byte big-endian
    pub value: Vec<u8>,
    /// AVL proof bytes for the lookup
    pub proof: Vec<u8>,
}

/// Reserve lookup proof for context var #7 in redemption transactions
/// Proves that already_redeemed exists in the reserve's AVL tree at key hash(ownerKey||receiverKey)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReserveLookupProof {
    /// The AVL tree key: blake2b256(ownerKey || receiverKey) (32 bytes)
    pub key: Vec<u8>,
    /// The value: timestamp || already_redeemed (16 bytes BE, zero-filled for first redemption)
    pub value: Vec<u8>,
    /// AVL proof bytes for the lookup; a proof of absence for a first redemption.
    /// Always present: context var #7 is mandatory on-chain.
    pub proof: Option<Vec<u8>>,
}

/// Key for note lookup: the denomination-derived debt-tree key
/// (blake2b256(issuer ‖ receiver) for ERG, blake2b256(issuer ‖ receiver ‖ tokenId)
/// for token denominations)
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NoteKey {
    /// Denomination-derived debt-tree key hash (32 bytes)
    pub key_hash: [u8; 32],
}

impl NoteKey {
    /// Create a note key from issuer and recipient public keys and the denomination
    pub fn from_assets(
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Self {
        let key_hash = denomination.debt_key(issuer_pubkey, recipient_pubkey);
        Self { key_hash }
    }

    /// Create an ERG-denominated note key (blake2b256(issuer ‖ receiver)).
    pub fn from_keys(issuer_pubkey: &PubKey, recipient_pubkey: &PubKey) -> Self {
        Self::from_assets(issuer_pubkey, recipient_pubkey, &DenomKey::Erg)
    }

    /// Convert note key to bytes for AVL tree
    pub fn to_bytes(&self) -> Vec<u8> {
        self.key_hash.to_vec()
    }

    /// Create a note key from bytes (32-byte hash)
    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self { key_hash: *bytes }
    }
}

/// A redemption operation observed on-chain in a reserve lineage (issue #15 review N14).
///
/// Extracted from a confirmed spend of a reserve box: the receiver key and timestamp come
/// from the spending transaction's context extension (vars #1 and #4), and `redeemed_delta`
/// is the collateral decrease between the spent box and its successor. The mirror applies it
/// read-modify-write: the new cumulative value is the tree's current already_redeemed for the
/// key plus `redeemed_delta`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainReserveOp {
    /// Recipient (creditor) public key. The reserve tree key is
    /// blake2b256(issuer ‖ recipient) — without the token id, matching both reserve
    /// contracts (`basis.es` and `basis-token.es` both use `reserveKey`).
    pub recipient_pubkey: PubKey,
    /// Note timestamp from the spending transaction's extension var #4.
    pub timestamp: u64,
    /// Collateral decrease in this redemption generation (nanoERG or token units).
    pub redeemed_delta: u64,
}

/// Where a reserve lineage walk found a state consistent with the local mirror
/// (issue #15 review N14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReserveSyncPoint {
    /// A generation's R5 equals the current mirror digest: apply the collected ops on top
    /// of the pair's replayed journal state.
    Mirror,
    /// The walk reached the lineage root (empty tree) without matching the mirror: replace
    /// the pair's state wholesale, dropping phantom optimistic updates that never confirmed.
    Genesis,
}

/// Status information for a public key
#[derive(Debug, Clone, PartialEq)]
pub struct KeyStatus {
    /// Total issued debt
    pub total_debt: u64,
    /// On-chain collateral
    pub collateral: u64,
    /// Collateralization ratio (collateral / debt)
    pub collateralization_ratio: f64,
    /// Number of outstanding notes
    pub note_count: usize,
    /// Last update timestamp
    pub last_updated: u64,
}

/// Timestamp residue (`timestamp % 1000`, in milliseconds) reserved for
/// cross-denomination exchanges (`POST /notes/exchange`, issue #17).
///
/// An exchange carries the issuer's signature over each edge's standard note
/// message at its new total: they become the stored notes' signatures, which
/// redemption needs, so the issuer's to-edge signature is a valid note on its
/// own. If `POST /notes` accepted it, the to-edge increase would apply before
/// the exchange is submitted, while it is staged, or after phase 2 cancelled
/// it, bypassing the two-phase rule. Hence an exchange's timestamp must end in
/// 995 ms and an ordinary note's must not ([`NoteError::ReservedTimestamp`]).
pub const EXCHANGE_TS_MS: u64 = 995;

/// Does `timestamp` have the exchange residue ([`EXCHANGE_TS_MS`])?
pub fn is_exchange_timestamp(timestamp: u64) -> bool {
    timestamp % 1000 == EXCHANGE_TS_MS
}

/// The timestamp an exchange can use at `now_ms`: the latest one at or before
/// `now_ms` that ends in the exchange residue ([`EXCHANGE_TS_MS`]), at most
/// 999 ms back. If it is not newer than both edges' current timestamps, the
/// next one is a second later.
pub fn exchange_timestamp(now_ms: u64) -> u64 {
    now_ms.saturating_sub((now_ms % 1000 + 1000 - EXCHANGE_TS_MS) % 1000)
}

/// A timestamp an ordinary note can use at `now_ms`: `now_ms` itself, or one
/// millisecond earlier when `now_ms` ends in the exchange residue
/// ([`EXCHANGE_TS_MS`]), which `POST /notes` refuses.
pub fn ordinary_note_timestamp(now_ms: u64) -> u64 {
    if is_exchange_timestamp(now_ms) {
        now_ms - 1
    } else {
        now_ms
    }
}

/// Error types for note operations
#[derive(Debug)]
pub enum NoteError {
    InvalidSignature,
    AmountOverflow,
    FutureTimestamp,
    PastTimestamp,
    /// A note tried to lower the committed cumulative debt for an existing (issuer, recipient)
    /// pair. Only the creditor can consent to that; the debtor's signature is not enough.
    DebtDecreaseNotPermitted {
        previous: u64,
        requested: u64,
    },
    /// The amount or timestamp exceeds the range the on-chain contract can
    /// represent. ErgoScript reads both with the signed `byteArrayToLong`, so
    /// any value >= 2^63 comes out negative on-chain and the note can never
    /// redeem against the reserve (S3 bypass).
    AmountExceedsContractRange {
        field: &'static str,
        value: u64,
    },
    /// No note exists for the requested (issuer, recipient) pair.
    NotFound,
    /// The note is not committed in the latest confirmed on-chain tracker box,
    /// so no committed-state proof can be generated for it yet.
    NoteNotConfirmed,
    /// A cross-denomination exchange request was malformed (same denominations,
    /// zero amounts, a timestamp that does not end in 995 ms, or it would push
    /// an edge below its already-redeemed amount).
    InvalidExchange(String),
    /// The note's timestamp ends in 995 ms, the residue reserved for exchanges
    /// ([`EXCHANGE_TS_MS`]). An ordinary note may not use it, so an exchange's
    /// issuer-signed to-edge note can never be applied on its own.
    ReservedTimestamp,
    /// The exchange was rejected by the recipient's acceptance policy in the
    /// target denomination. Evaluated inside the tracker thread against the
    /// pre-mutation state (finding #8), so a rejection is atomic with the
    /// would-be mutation.
    AcceptancePolicy(String),
    /// The note is bound to a different tracker NFT ID than this tracker's.
    /// Accepting it would pin debt that can never redeem against this tracker's
    /// reserves (issue #15 C3).
    TrackerIdMismatch,
    /// The note's committed on-chain total is greater than its current local
    /// total, i.e. a consented debt decrease (exchange) has not been committed
    /// yet. Building a redemption against the committed value would redeem more
    /// than the issuer currently owes on the edge (issue #17).
    StaleCommittedDebt {
        committed: u64,
        local: u64,
    },
    RedemptionTooEarly,
    InsufficientCollateral,
    StorageError(String),
    UnsupportedOperation,
}

impl From<secp256k1::Error> for NoteError {
    fn from(_: secp256k1::Error) -> Self {
        NoteError::InvalidSignature
    }
}

/// Pre-mutation tracker state handed to an exchange's acceptance-policy check
/// (finding #8). The check must run atomically with the mutation, so the
/// tracker thread supplies the exact state the exchange is about to change
/// instead of the API handler racing concurrent commands with a stale snapshot.
pub struct ExchangeAcceptanceView {
    /// The to-edge note before the exchange (`None` when the edge is new).
    pub to_note: Option<IouNote>,
    /// All of the issuer's notes before the exchange.
    pub issuer_notes: Vec<IouNote>,
    /// Confirmation records (committed/pending cumulative totals) before the
    /// exchange, keyed by note-key hash.
    pub confirmations: std::collections::HashMap<[u8; 32], NoteConfirmation>,
}

/// Status of a persisted cross-denomination exchange (issue #17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingExchangeStatus {
    /// The to-edge increase is staged; it is applied once the from-edge
    /// decrease is committed and the from-reserve is verified unchanged.
    Staged,
    /// The exchange was abandoned during staging; `reason` explains why.
    Cancelled { reason: String },
}

/// Persisted record of a two-phase cross-denomination exchange (issue #17).
///
/// Phase 1 (request time) applies only the from-edge decrease and persists this
/// record holding the signed to-edge note. Phase 2 (driven by tracker box
/// confirmations) applies the to-edge increase once the from-decrease is
/// confirmed on-chain and the from-denomination reserve is verified unchanged,
/// so a creditor cannot redeem the old from-edge note AND collect the to-edge
/// increase. Applied records are deleted by
/// [`TrackerStateManager::process_staged_exchanges`]. See
/// `specs/ergo/exchange_atomicity.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingExchangeRecord {
    pub issuer_pubkey: PubKey,
    pub recipient_pubkey: PubKey,
    pub from_denomination: DenomKey,
    /// The from-edge's collected total before the exchange decrease.
    pub from_old_total: u64,
    /// The from-edge's collected total after the decrease (applied in phase 1).
    pub from_new_total: u64,
    pub to_denomination: DenomKey,
    /// The issuer-signed to-edge note to apply in phase 2
    /// (`amount_collected == to_new_total`).
    pub to_note: IouNote,
    /// The to-edge's collected total before the exchange (`None` when the edge
    /// was new). Phase 2 refuses to apply if the edge changed meanwhile.
    pub to_base_collected: Option<u64>,
    /// Box id of the issuer's canonical from-denomination reserve at exchange
    /// time. Phase 2 requires it to still be unspent with an R5 digest equal to
    /// the tracker's reserve-tree digest.
    pub reserve_box_id: String,
    /// Unix timestamp (millis) when the exchange was staged.
    pub created_at: u64,
    pub status: PendingExchangeStatus,
}

/// Minimal info the tracker box updater needs to observe a staged exchange
/// (issue #17 phase 2).
#[derive(Debug, Clone)]
pub struct StagedExchangeInfo {
    /// From-edge note key hash (the staged record's key).
    pub key: [u8; 32],
    /// The from-denomination reserve box whose on-chain state must be unchanged.
    pub reserve_box_id: String,
}

/// On-chain observation of one staged exchange's reserve box, gathered by the
/// tracker box updater (issue #17 phase 2).
#[derive(Debug, Clone)]
pub struct ExchangeObservation {
    /// From-edge note key hash of the staged exchange.
    pub key: [u8; 32],
    /// The reserve box's on-chain R5 digest, or `None` when the box is no
    /// longer unspent (spent by a redemption, top-up, or refund completion).
    pub reserve_r5_digest: Option<[u8; 33]>,
}

/// Outcome of a phase-2 pending-exchange pass (issue #17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProcessedExchanges {
    /// Staged exchanges whose to-edge increase was applied.
    pub applied: usize,
    /// Staged exchanges cancelled (reason recorded on the persisted record).
    pub cancelled: usize,
}

/// Phase-2 decision for one staged exchange (issue #17).
#[derive(Debug, Clone, PartialEq, Eq)]
enum StagedExchangeDecision {
    /// Apply the staged to-edge increase.
    Apply,
    /// Cancel the exchange; the string is the persisted reason.
    Cancel(String),
    /// Keep the exchange staged (from-edge not confirmed yet, or no
    /// observation available this cycle).
    Wait,
}

/// Boxed acceptance-policy check for an exchange (see
/// [`TrackerStateManager::exchange_debt_checked`]). `Err(reason)` aborts the
/// exchange without mutating.
pub type ExchangeAcceptanceCheckFn =
    Box<dyn FnOnce(ExchangeAcceptanceView) -> Result<(), String> + Send>;

/// Validity window for a signed exchange (issue #15 review N10): the exchange
/// timestamp must be at most this far in the past. A held exchange expires
/// instead of staying replayable against edges that moved since it was signed.
const EXCHANGE_VALIDITY_WINDOW_MS: u64 = 60 * 60 * 1000;

/// Tracker state manager with persistent AVL tree
pub struct TrackerStateManager {
    avl_state: basis_trees::BasisAvlTree,
    current_state: TrackerState,
    storage: persistence::NoteStorage,
    /// Per-(issuer, denomination) reserve AVL trees tracking
    /// hash(ownerKey || receiverKey) -> (timestamp, already_redeemed) (16 bytes BE).
    /// Each (issuer, denomination) pair has its own tree so that a fresh reserve
    /// starts from the empty tree digest and first redemptions succeed even if other
    /// issuers or denominations have redemption history.
    ///
    /// NOTE: Each on-chain reserve box has its own R5 digest, so this design assumes ONE
    /// active reserve per (issuer, denomination). That assumption is load-bearing, not
    /// cosmetic: a note's signed message is only
    /// `debtKey || totalDebt || timestamp || trackerNftId` and is not bound to a reserve box,
    /// so with two reserves of the same denomination under the same owner and tracker the
    /// SAME note redeems in full against EACH of them -- overpaying the creditor and
    /// draining the owner's other reserves to do it.
    ///
    /// This cannot be fixed here (the redemption state lives in the contract's per-box R5),
    /// so the tracker fails closed instead: see `ReserveTracker::resolve_issuer_reserve`,
    /// which returns an error for a multi-reserve (issuer, denomination) pair.
    /// See specs/pr14_triage.md (C3) and specs/ergo/multi_collateral_reserves.md.
    reserve_avl_states: std::collections::HashMap<(PubKey, DenomKey), basis_trees::BasisAvlTree>,
    /// Per-note confirmation records, keyed by note key (32 bytes).
    confirmations: std::collections::HashMap<NoteKeyBytes, NoteConfirmation>,
    /// AVL root digest of the latest confirmed on-chain tracker box (R5).
    /// Redemption proofs must be generated against this committed state, not the
    /// live tree: any note posted after the last on-chain commitment changes the
    /// live digest, which would make live-tree proofs fail against the on-chain
    /// tracker box (issue #15 S6). `None` until an update confirms or the updater
    /// observes a matching on-chain digest after restart.
    confirmed_digest: Option<[u8; 33]>,
    /// First-insertion order of the keys in the live tracker tree. AVL+ tree
    /// shape depends on it; persisted so a restart rebuilds the same shape
    /// (and therefore the same digest) as the tree the updater committed
    /// (issue #15 follow-up N2).
    insertion_order: Vec<NoteKeyBytes>,
    /// Set member of `insertion_order` for O(1) first-insert checks.
    known_tree_keys: std::collections::HashSet<NoteKeyBytes>,
    /// Recent live-tree snapshots (newest last, capped). Lets
    /// `mark_notes_pending` honor a digest that was read before concurrent
    /// note posts moved the live tree on (N2 updater race).
    recent_snapshots: std::collections::VecDeque<TreeSnapshot>,
    /// Snapshot pinned for the in-flight tracker update transaction.
    /// In-memory only: pending state does not survive a restart.
    pending_snapshot: Option<TreeSnapshot>,
    /// Snapshot behind the latest confirmed on-chain digest. Persisted;
    /// committed redemption proofs are generated from this exact tree.
    committed_snapshot: Option<TreeSnapshot>,
    /// Set when a canonical tree rebuild failed after storage was committed
    /// (issue #20): the live tree is then stale relative to storage, and
    /// `update_state` retries the rebuild before refreshing the committed
    /// digest. The old (valid) tree is kept in place meanwhile, so a
    /// half-rebuilt tree is never committed.
    tree_dirty: bool,
    /// Test-only fault-injection hook: while set, `rebuild_tree_canonically`
    /// returns an error without touching the live tree (issue #20 tests).
    #[cfg(test)]
    fail_tree_rebuild: bool,
}

impl TrackerStateManager {
    /// Create a new tracker state manager with the configured storage location.
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        tracing::debug!("Creating TrackerStateManager...");

        // Use the configured storage location
        tracing::debug!("Opening note storage...");
        let storage_path = data_dir.as_ref().join("notes");
        let storage = match persistence::NoteStorage::open(&storage_path) {
            Ok(storage) => {
                tracing::debug!("Note storage opened successfully at: {:?}", storage_path);
                // Rebuild indices to ensure all existing notes are indexed
                // (especially important after upgrading to indexed storage)
                match storage.rebuild_indices() {
                    Ok(count) => tracing::info!("Note indices rebuilt: {} notes indexed", count),
                    Err(e) => tracing::warn!("Failed to rebuild note indices: {:?}", e),
                }
                storage
            }
            Err(e) => {
                tracing::error!("Failed to initialize note storage: {:?}", e);
                // Fallback to in-memory storage if file storage fails
                // In production, this should handle errors properly
                panic!("Failed to initialize note storage: {:?}", e);
            }
        };

        // Create in-memory AVL tree
        let avl_state = match basis_trees::BasisAvlTree::new() {
            Ok(tree) => {
                tracing::debug!("In-memory AVL tree created successfully");
                tree
            }
            Err(e) => {
                tracing::error!("Failed to initialize AVL tree: {:?}", e);
                panic!("Failed to initialize AVL tree: {:?}", e);
            }
        };

        // Per-issuer reserve AVL trees start empty; they are populated as redemptions complete.
        let reserve_avl_states = std::collections::HashMap::new();

        // N2: the persisted first-insertion order and committed tree snapshot
        // let the rebuild below reproduce the exact tree shape (and digest)
        // the updater committed on-chain.
        let insertion_order = storage.load_tracker_insertion_order().unwrap_or_else(|e| {
            tracing::warn!(
                "Failed to load tracker insertion order, starting empty: {:?}",
                e
            );
            Vec::new()
        });
        let known_tree_keys = insertion_order.iter().copied().collect();
        let committed_snapshot = storage.load_committed_snapshot().unwrap_or_else(|e| {
            tracing::warn!("Failed to load committed tree snapshot: {:?}", e);
            None
        });
        let confirmed_digest = committed_snapshot.as_ref().map(|s| s.digest);

        // Rebuild AVL tree from all stored notes to ensure consistency after restart
        let mut manager = Self {
            avl_state,
            current_state: TrackerState {
                avl_root_digest: [0u8; 33],
                last_commit_height: 0,
                last_update_timestamp: 0,
            },
            storage,
            reserve_avl_states,
            confirmations: std::collections::HashMap::new(),
            confirmed_digest,
            insertion_order,
            known_tree_keys,
            recent_snapshots: std::collections::VecDeque::new(),
            pending_snapshot: None,
            committed_snapshot,
            tree_dirty: false,
            #[cfg(test)]
            fail_tree_rebuild: false,
        };

        if let Err(e) = manager.rebuild_avl_tree() {
            tracing::warn!("Failed to rebuild AVL tree from storage: {:?}", e);
        }

        // Rebuild confirmation records from storage and mark every stored note as
        // LocalOnly until the updater confirms otherwise.
        manager.rebuild_confirmations();

        // Rebuild per-issuer reserve AVL trees from the persisted journal so that
        // redemptions can continue after a server restart without manual repair.
        if let Err(e) = manager.rebuild_reserve_avl_trees() {
            tracing::warn!("Failed to rebuild reserve AVL trees from storage: {:?}", e);
        }

        tracing::debug!("TrackerStateManager created successfully");
        manager
    }

    /// Rebuild the AVL tree from all notes stored in the database.
    /// This is critical after server restart to ensure the AVL tree matches
    /// the on-chain commitment. AVL trees are insertion-order sensitive,
    /// so notes are replayed in the persisted first-insertion order.
    pub fn rebuild_avl_tree(&mut self) -> Result<(), NoteError> {
        tracing::info!("Rebuilding AVL tree from stored notes...");

        let mut fresh = basis_trees::BasisAvlTree::new().map_err(|e| {
            NoteError::StorageError(format!("Failed to create fresh AVL tree: {:?}", e))
        })?;
        self.populate_tree_from_storage(&mut fresh)?;
        self.avl_state = fresh;

        self.update_state();
        let root_digest = self.current_state.avl_root_digest;
        tracing::info!(
            "AVL tree rebuilt successfully with root digest: {}",
            hex::encode(root_digest)
        );

        Ok(())
    }

    /// Apply all stored notes to `tree`, replaying the persisted
    /// first-insertion order so the rebuilt tree has the same shape — and
    /// therefore the same digest — as the live tree the updater committed
    /// (issue #15 follow-up N2). Keys without a recorded position (a database
    /// that predates insertion-order persistence) are appended in timestamp
    /// order, the pre-fix rebuild order, and their positions are recorded.
    fn populate_tree_from_storage(
        &mut self,
        tree: &mut basis_trees::BasisAvlTree,
    ) -> Result<(), NoteError> {
        let notes_with_issuer = self
            .storage
            .get_all_notes_with_issuer()
            .map_err(|e| NoteError::StorageError(format!("Failed to get all notes: {:?}", e)))?;

        let mut by_key: std::collections::HashMap<NoteKeyBytes, (u64, u64)> = notes_with_issuer
            .iter()
            .map(|(issuer, note)| {
                (
                    Self::confirmation_key(issuer, &note.recipient_pubkey, &note.denomination),
                    (note.amount_collected, note.timestamp),
                )
            })
            .collect();

        let insertion_order = self.insertion_order.clone();
        for key in &insertion_order {
            if let Some((value, _)) = by_key.remove(key) {
                tree.update(key.to_vec(), value.to_be_bytes().to_vec())
                    .map_err(|e| {
                        NoteError::StorageError(format!(
                            "AVL tree update failed during rebuild: {:?}",
                            e
                        ))
                    })?;
            }
        }

        if !by_key.is_empty() {
            let mut remaining: Vec<(NoteKeyBytes, (u64, u64))> = by_key.into_iter().collect();
            remaining.sort_by_key(|(_, (_, timestamp))| *timestamp);
            for (key, (value, _)) in &remaining {
                tree.update(key.to_vec(), value.to_be_bytes().to_vec())
                    .map_err(|e| {
                        NoteError::StorageError(format!(
                            "AVL tree update failed during rebuild: {:?}",
                            e
                        ))
                    })?;
            }
            for (key, _) in &remaining {
                self.known_tree_keys.insert(*key);
                self.insertion_order.push(*key);
            }
            if let Err(e) = self
                .storage
                .store_tracker_insertion_order(&self.insertion_order)
            {
                tracing::error!("Failed to persist tracker insertion order: {:?}", e);
            }
        }
        Ok(())
    }

    /// Create a new tracker state manager with temporary storage (used in tests only)
    pub fn new_with_temp_storage() -> Self {
        tracing::debug!("Creating TrackerStateManager (test version with temporary storage)...");

        // Use a temporary directory for storage to avoid test conflicts
        tracing::debug!("Opening note storage...");
        let unique_id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let storage_path = std::env::temp_dir().join(format!(
            "basis_test_{}_{}_{}",
            unique_id,
            std::process::id(),
            rand::random::<u64>()
        ));

        // Try to clean up any existing storage at this path first
        let _ = std::fs::remove_dir_all(&storage_path);

        let storage = match persistence::NoteStorage::open(&storage_path) {
            Ok(storage) => {
                tracing::debug!("Note storage opened successfully at: {:?}", storage_path);
                storage
            }
            Err(e) => {
                tracing::error!(
                    "Failed to initialize note storage: {:?}. Retrying with new path...",
                    e
                );

                // Create a new unique path if the first one failed
                let unique_id_retry = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
                    + rand::random::<u128>();
                let storage_path_retry = std::env::temp_dir().join(format!(
                    "basis_test_retry_{}_{}_{}",
                    unique_id_retry,
                    std::process::id(),
                    rand::random::<u64>()
                ));

                // Try to clean up the retry path as well
                let _ = std::fs::remove_dir_all(&storage_path_retry);

                match persistence::NoteStorage::open(&storage_path_retry) {
                    Ok(storage) => {
                        tracing::debug!(
                            "Note storage opened successfully at retry path: {:?}",
                            storage_path_retry
                        );
                        storage
                    }
                    Err(e2) => {
                        tracing::error!("Failed to initialize note storage on retry: {:?}", e2);
                        // Fallback to in-memory storage if file storage fails
                        // In production, this should handle errors properly
                        panic!("Failed to initialize note storage: {:?}", e);
                    }
                }
            }
        };

        // Create in-memory AVL tree
        let avl_state = match basis_trees::BasisAvlTree::new() {
            Ok(tree) => {
                tracing::debug!("In-memory AVL tree created successfully");
                tree
            }
            Err(e) => {
                tracing::error!("Failed to initialize AVL tree: {:?}", e);
                panic!("Failed to initialize AVL tree: {:?}", e);
            }
        };

        // Per-issuer reserve AVL trees start empty in test instances.
        let reserve_avl_states = std::collections::HashMap::new();

        let insertion_order = storage.load_tracker_insertion_order().unwrap_or_default();
        let known_tree_keys = insertion_order.iter().copied().collect();
        let committed_snapshot = storage.load_committed_snapshot().ok().flatten();
        let confirmed_digest = committed_snapshot.as_ref().map(|s| s.digest);

        tracing::debug!("TrackerStateManager created successfully");
        let mut manager = Self {
            avl_state,
            current_state: TrackerState {
                avl_root_digest: [0u8; 33],
                last_commit_height: 0,
                last_update_timestamp: 0,
            },
            storage,
            reserve_avl_states,
            confirmations: std::collections::HashMap::new(),
            confirmed_digest,
            insertion_order,
            known_tree_keys,
            recent_snapshots: std::collections::VecDeque::new(),
            pending_snapshot: None,
            committed_snapshot,
            tree_dirty: false,
            #[cfg(test)]
            fail_tree_rebuild: false,
        };

        // Rebuild AVL tree and confirmations so test instances mirror production.
        if let Err(e) = manager.rebuild_avl_tree() {
            tracing::warn!("Failed to rebuild AVL tree in test instance: {:?}", e);
        }
        manager.rebuild_confirmations();

        manager
    }

    /// Reject values the on-chain contract cannot represent.
    ///
    /// The reserve contract reads `totalDebt` and `timestamp` with ErgoScript's
    /// signed `byteArrayToLong`, so any value >= 2^63 comes out negative
    /// on-chain: the creditor's claim would be permanently bricked (the
    /// contract's collateral arithmetic no longer matches the tracker's).
    fn validate_contract_range(note: &IouNote) -> Result<(), NoteError> {
        if note.amount_collected > i64::MAX as u64 {
            return Err(NoteError::AmountExceedsContractRange {
                field: "amount_collected",
                value: note.amount_collected,
            });
        }
        if note.timestamp > i64::MAX as u64 {
            return Err(NoteError::AmountExceedsContractRange {
                field: "timestamp",
                value: note.timestamp,
            });
        }
        Ok(())
    }

    /// Add a new note to the tracker state
    /// Updates the AVL tree with hash(issuer||receiver) -> totalDebt mapping
    pub fn add_note(&mut self, issuer_pubkey: &PubKey, note: &IouNote) -> Result<(), NoteError> {
        Self::validate_contract_range(note)?;

        // The exchange residue is reserved: an exchange's issuer-signed to-edge
        // note is a valid note on its own, and must apply only in phase 2
        // (issue #17).
        if is_exchange_timestamp(note.timestamp) {
            return Err(NoteError::ReservedTimestamp);
        }

        // Validate that timestamp is not in the future
        let current_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| NoteError::StorageError("Failed to get current time".to_string()))?
            .as_millis() as u64;

        if note.timestamp > current_time {
            return Err(NoteError::FutureTimestamp);
        }

        // Carry the already-redeemed amount forward from the previous note for this pair.
        //
        // A new note for an existing (issuer, recipient) pair is an increase of the SAME cumulative
        // debt, not a fresh claim. Persisting the incoming note verbatim would reset
        // `amount_redeemed` to 0 and destroy the outstanding-debt / FIFO accounting, so the
        // tracker's view of "how much of this edge is still outstanding" would grow without bound.
        //
        // Only the LOCAL record is adjusted: the AVL value committed on-chain is `amount_collected`,
        // which the contract pins, so the signed message and the on-chain commitment are unchanged.
        // The per-issuer reserve AVL tree (which is what the contract actually reads) is untouched.
        let mut note_to_store = note.clone();

        // Check if there is an existing note with the same issuer-recipient pair
        // and ensure the new timestamp is greater than the existing one (ever increasing).
        // Only `NotFound` means "first note for this pair": a storage or decode
        // error must propagate, not silently skip the timestamp and
        // debt-monotonicity checks below.
        match self.lookup_note(issuer_pubkey, &note.recipient_pubkey, &note.denomination) {
            Ok(existing_note) => {
                if note.timestamp <= existing_note.timestamp {
                    return Err(NoteError::PastTimestamp);
                }
                note_to_store.amount_redeemed = existing_note.amount_redeemed;
                // SECURITY: cumulative debt may never decrease without the creditor's consent.
                //
                // The contract pins every redemption to the tracker tree, so lowering the committed
                // totalDebt for an (issuer, recipient) pair makes every existing note for that pair
                // permanently unredeemable: `trackerDebtCorrect` fails in the normal path AND in the
                // emergency path, because both compare the note's totalDebt against the committed value.
                // A debtor could therefore post totalDebt = 0, wait out the reserve's refund waiting
                // period, and withdraw the collateral while the creditor's claim is silently dead.
                //
                // The debtor's signature proves that the debtor consents, never that the creditor does.
                // Transferring debt to a *different* creditor is unaffected, because that is a different
                // key in the tree; reducing an existing creditor's claim is not something the debtor can
                // do unilaterally.
                if note.amount_collected < existing_note.amount_collected {
                    return Err(NoteError::DebtDecreaseNotPermitted {
                        previous: existing_note.amount_collected,
                        requested: note.amount_collected,
                    });
                }
            }
            Err(NoteError::NotFound) => {}
            Err(e) => return Err(e),
        }

        // Verify the note signature before storing it
        note.verify_signature(issuer_pubkey).map_err(|e| {
            tracing::error!("Invalid note signature when adding note: {:?}", e);
            NoteError::InvalidSignature
        })?;

        // Prepare AVL tree key: the denomination-derived debt key
        let key = NoteKey::from_assets(issuer_pubkey, &note.recipient_pubkey, &note.denomination);
        let key_bytes = key.to_bytes();

        // Value is just the totalDebt (amount_collected) as 8-byte big-endian
        // This matches the contract spec: hash(A||B) -> totalDebt
        let value_bytes = note.amount_collected.to_be_bytes().to_vec();

        // Persist FIRST (a single atomic batch inside store_note): a storage
        // failure then leaves nothing changed anywhere. The in-memory tree is
        // updated after, so a tree failure leaves storage merely AHEAD of the
        // tree — the safe direction: the committed digest lacks a note the
        // tracker cannot prove yet, which is indistinguishable from the normal
        // "local, not yet committed" state, and the dirty flag makes
        // update_state rebuild the tree from storage before the next commit.
        // (The reverse order committed debt the tracker had no record of —
        // issue #20 follow-up.)
        self.storage.store_note(issuer_pubkey, &note_to_store)?;
        let mut key32 = [0u8; 32];
        key32.copy_from_slice(&key_bytes);
        self.record_key_insertion(&key32);
        if let Err(e) = self.avl_state.update(key_bytes.clone(), value_bytes) {
            self.tree_dirty = true;
            tracing::error!(
                "Note stored but the live tree update failed; the tree is stale and will be rebuilt from storage before the next digest update: {:?}",
                e
            );
            return Err(NoteError::StorageError(e.to_string()));
        }
        self.update_state();

        // Recompute the confirmation status for this note based on the
        // new local value versus the confirmed/pending values. The local
        // value has just changed, so the note is only Confirmed/Pending
        // if the new value matches what is already on-chain / in-flight.
        self.recompute_confirmation_status(&key32, note.amount_collected);

        Ok(())
    }

    /// Convert an issuer/recipient/denomination triple into the fixed-size confirmation key.
    fn confirmation_key(
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> NoteKeyBytes {
        let key = NoteKey::from_assets(issuer_pubkey, recipient_pubkey, denomination);
        let bytes = key.to_bytes();
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        out
    }

    /// Recompute a single note's confirmation status from its local value versus
    /// the cached confirmed/pending values. Persists the result best-effort.
    fn recompute_confirmation_status(&mut self, key: &NoteKeyBytes, local_value: u64) {
        let entry = self
            .confirmations
            .entry(*key)
            .or_insert_with(NoteConfirmation::local_only);

        let confirmed = entry.confirmed_total_debt;
        let pending = entry.pending_total_debt;

        entry.status = if Some(local_value) == confirmed {
            NoteConfirmationStatus::Confirmed
        } else if Some(local_value) == pending {
            NoteConfirmationStatus::Pending
        } else {
            NoteConfirmationStatus::LocalOnly
        };

        let _ = self.storage.store_confirmation(key, entry);
    }

    /// Rebuild the in-memory confirmation map from storage. Called on startup.
    ///
    /// On-chain state may have advanced while the server was offline, so we keep
    /// the persisted `confirmed_total_debt` metadata but recompute the status from
    /// the current local value and clear any pending in-flight state (pending
    /// transactions do not survive a restart).
    pub fn rebuild_confirmations(&mut self) {
        self.confirmations.clear();

        let notes = match self.storage.get_all_notes_with_issuer() {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!("Failed to load notes for confirmation rebuild: {:?}", e);
                return;
            }
        };

        let stored = self.storage.get_all_confirmations().unwrap_or_default();
        let stored_map: std::collections::HashMap<NoteKeyBytes, NoteConfirmation> =
            stored.into_iter().collect();

        for (issuer_pubkey, note) in &notes {
            let key =
                Self::confirmation_key(issuer_pubkey, &note.recipient_pubkey, &note.denomination);
            let mut record = stored_map.get(&key).cloned().unwrap_or_default();

            // Pending state does not survive a restart.
            record.pending_total_debt = None;
            record.pending_tx_id = None;

            let local_value = note.amount_collected;
            record.status = if Some(local_value) == record.confirmed_total_debt {
                NoteConfirmationStatus::Confirmed
            } else {
                NoteConfirmationStatus::LocalOnly
            };

            self.confirmations.insert(key, record);
        }

        tracing::info!(
            "Rebuilt confirmation records for {} notes",
            self.confirmations.len()
        );
    }

    /// Get a clone of the confirmation record for a note, if one exists.
    pub fn get_confirmation(
        &self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Option<NoteConfirmation> {
        let key = Self::confirmation_key(issuer_pubkey, recipient_pubkey, denomination);
        self.confirmations.get(&key).cloned()
    }

    /// Get a snapshot of all confirmation records keyed by note key.
    pub fn all_confirmations(&self) -> std::collections::HashMap<NoteKeyBytes, NoteConfirmation> {
        self.confirmations.clone()
    }

    /// Mark every note in the tree snapshot behind `digest` whose snapshotted
    /// value differs from its confirmed value as `Pending`, recording the
    /// value the in-flight update transaction will commit. The snapshot — not
    /// the current note values — decides what is marked: the update commits
    /// exactly that tree, however many notes were posted since the digest was
    /// read (issue #15 follow-up N2). Returns the number of notes transitioned
    /// to `Pending`.
    pub fn mark_notes_pending(
        &mut self,
        digest: [u8; 33],
        tx_id: &str,
        submitted_height: u64,
    ) -> Result<usize, NoteError> {
        let _ = submitted_height;
        let snapshot = self.snapshot_for_digest(&digest)?;
        self.pending_snapshot = Some(snapshot.clone());
        let mut count = 0usize;

        for (key, value) in &snapshot.entries {
            let entry = self
                .confirmations
                .entry(*key)
                .or_insert_with(NoteConfirmation::local_only);

            if Some(*value) != entry.confirmed_total_debt {
                entry.pending_total_debt = Some(*value);
                entry.pending_tx_id = Some(tx_id.to_string());
                entry.status = NoteConfirmationStatus::Pending;
                let _ = self.storage.store_confirmation(key, entry);
                count += 1;
            }
        }

        tracing::info!(
            "Marked {} notes as pending for update tx {} (digest {})",
            count,
            tx_id,
            hex::encode(digest)
        );
        Ok(count)
    }

    /// Promote the tree snapshot behind `digest` to the committed state:
    /// every note in the snapshot gets its snapshotted value as the confirmed
    /// value, and the snapshot becomes what committed redemption proofs are
    /// generated from (persisted, so proofs survive a restart). A note whose
    /// local value moved past the snapshotted value while the update was in
    /// flight keeps the snapshotted value as confirmed and drops back to
    /// `LocalOnly` (N2). Returns the number of notes in the confirmed tree.
    pub fn confirm_pending_notes(
        &mut self,
        digest: [u8; 33],
        box_id: &str,
        height: u64,
    ) -> Result<usize, NoteError> {
        let snapshot = self.snapshot_for_digest(&digest)?;
        self.confirmed_digest = Some(digest);
        if let Err(e) = self.storage.store_committed_snapshot(&snapshot) {
            tracing::error!("Failed to persist committed tree snapshot: {:?}", e);
        }
        self.committed_snapshot = Some(snapshot.clone());
        if self.pending_snapshot.as_ref().map(|p| p.digest) == Some(digest) {
            self.pending_snapshot = None;
        }

        let local_values: std::collections::HashMap<NoteKeyBytes, u64> = self
            .storage
            .get_all_notes_with_issuer()?
            .iter()
            .map(|(issuer, note)| {
                (
                    Self::confirmation_key(issuer, &note.recipient_pubkey, &note.denomination),
                    note.amount_collected,
                )
            })
            .collect();

        let mut count = 0usize;
        for (key, value) in &snapshot.entries {
            let entry = self
                .confirmations
                .entry(*key)
                .or_insert_with(NoteConfirmation::local_only);
            entry.confirmed_total_debt = Some(*value);
            entry.pending_total_debt = None;
            entry.pending_tx_id = None;
            entry.confirmed_box_id = Some(box_id.to_string());
            entry.confirmed_height = Some(height);
            entry.status = if local_values.get(key) == Some(value) {
                NoteConfirmationStatus::Confirmed
            } else {
                NoteConfirmationStatus::LocalOnly
            };
            let _ = self.storage.store_confirmation(key, entry);
            count += 1;
        }

        tracing::info!(
            "Confirmed {} notes in tracker box {} at height {}",
            count,
            box_id,
            height
        );
        Ok(count)
    }

    /// Revert every `Pending` note back to its prior state (used when an update
    /// transaction is dropped or rejected). Clears pending metadata and recomputes
    /// the status from the local value versus the confirmed value. Returns the
    /// number of notes reverted.
    pub fn revert_pending_notes(&mut self) -> Result<usize, NoteError> {
        self.pending_snapshot = None;
        let notes = self.storage.get_all_notes_with_issuer()?;
        let mut count = 0usize;

        for (issuer_pubkey, note) in &notes {
            let key =
                Self::confirmation_key(issuer_pubkey, &note.recipient_pubkey, &note.denomination);
            let is_pending = self
                .confirmations
                .get(&key)
                .map(|c| c.status == NoteConfirmationStatus::Pending)
                .unwrap_or(false);

            if is_pending {
                if let Some(entry) = self.confirmations.get_mut(&key) {
                    entry.pending_total_debt = None;
                    entry.pending_tx_id = None;
                    let local_value = note.amount_collected;
                    entry.status = if Some(local_value) == entry.confirmed_total_debt {
                        NoteConfirmationStatus::Confirmed
                    } else {
                        NoteConfirmationStatus::LocalOnly
                    };
                    let _ = self.storage.store_confirmation(&key, entry);
                    count += 1;
                }
            }
        }

        tracing::info!("Reverted {} pending notes to local state", count);
        Ok(count)
    }

    /// Reconcile confirmation records with an observed on-chain digest. The
    /// observed digest is always recorded as the committed state that redemption
    /// proofs are generated against. When the confirmed digest equals the current
    /// local digest, every note's local value is the confirmed value, so mark them
    /// all as `Confirmed` with the given box metadata. Returns the number of notes
    /// promoted to `Confirmed`.
    pub fn reconcile_with_confirmed_digest(
        &mut self,
        confirmed_digest: &[u8; 33],
        box_id: &str,
        height: u64,
    ) -> Result<usize, NoteError> {
        self.confirmed_digest = Some(*confirmed_digest);

        if confirmed_digest != &self.current_state.avl_root_digest {
            return Ok(0);
        }

        // The live tree IS the committed tree: pin it as the snapshot that
        // committed redemption proofs are generated from (N2). This is also
        // the path that recovers committed proofs when an update confirmed
        // while the tracker was offline.
        let snapshot = self.capture_live_snapshot();
        if let Err(e) = self.storage.store_committed_snapshot(&snapshot) {
            tracing::error!("Failed to persist committed tree snapshot: {:?}", e);
        }
        self.committed_snapshot = Some(snapshot);

        let notes = self.storage.get_all_notes_with_issuer()?;
        let mut count = 0usize;

        for (issuer_pubkey, note) in &notes {
            let key =
                Self::confirmation_key(issuer_pubkey, &note.recipient_pubkey, &note.denomination);
            let local_value = note.amount_collected;
            let entry = self
                .confirmations
                .entry(key)
                .or_insert_with(NoteConfirmation::local_only);

            if entry.status != NoteConfirmationStatus::Confirmed
                || entry.confirmed_total_debt != Some(local_value)
            {
                entry.confirmed_total_debt = Some(local_value);
                entry.pending_total_debt = None;
                entry.pending_tx_id = None;
                entry.confirmed_box_id = Some(box_id.to_string());
                entry.confirmed_height = Some(height);
                entry.status = NoteConfirmationStatus::Confirmed;
                let _ = self.storage.store_confirmation(&key, entry);
                count += 1;
            }
        }

        if count > 0 {
            tracing::info!(
                "Reconciled {} notes to confirmed digest {} (box {})",
                count,
                hex::encode(confirmed_digest),
                box_id
            );
        }
        Ok(count)
    }

    /// Update an existing note in the tracker state
    /// Updates the AVL tree with hash(issuer||receiver) -> totalDebt mapping
    pub fn update_note(&mut self, issuer_pubkey: &PubKey, note: &IouNote) -> Result<(), NoteError> {
        Self::validate_contract_range(note)?;

        // As in `add_note`: the exchange residue is reserved (issue #17).
        if is_exchange_timestamp(note.timestamp) {
            return Err(NoteError::ReservedTimestamp);
        }

        // Validate that timestamp is not in the future
        let current_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| NoteError::StorageError("Failed to get current time".to_string()))?
            .as_millis() as u64;

        if note.timestamp > current_time {
            return Err(NoteError::FutureTimestamp);
        }

        // Carry the already-redeemed amount forward from the previous note for this pair.
        //
        // A new note for an existing (issuer, recipient) pair is an increase of the SAME cumulative
        // debt, not a fresh claim. Persisting the incoming note verbatim would reset
        // `amount_redeemed` to 0 and destroy the outstanding-debt / FIFO accounting, so the
        // tracker's view of "how much of this edge is still outstanding" would grow without bound.
        //
        // Only the LOCAL record is adjusted: the AVL value committed on-chain is `amount_collected`,
        // which the contract pins, so the signed message and the on-chain commitment are unchanged.
        // The per-issuer reserve AVL tree (which is what the contract actually reads) is untouched.
        let mut note_to_store = note.clone();

        // Check if there is an existing note with the same issuer-recipient pair
        // and ensure the new timestamp is greater than the existing one (ever increasing).
        // Only `NotFound` means "first note for this pair": a storage or decode
        // error must propagate, not silently skip the timestamp and
        // debt-monotonicity checks below.
        match self.lookup_note(issuer_pubkey, &note.recipient_pubkey, &note.denomination) {
            Ok(existing_note) => {
                if note.timestamp <= existing_note.timestamp {
                    return Err(NoteError::PastTimestamp);
                }
                note_to_store.amount_redeemed = existing_note.amount_redeemed;
                // SECURITY: cumulative debt may never decrease without the creditor's consent.
                //
                // The contract pins every redemption to the tracker tree, so lowering the committed
                // totalDebt for an (issuer, recipient) pair makes every existing note for that pair
                // permanently unredeemable: `trackerDebtCorrect` fails in the normal path AND in the
                // emergency path, because both compare the note's totalDebt against the committed value.
                // A debtor could therefore post totalDebt = 0, wait out the reserve's refund waiting
                // period, and withdraw the collateral while the creditor's claim is silently dead.
                //
                // The debtor's signature proves that the debtor consents, never that the creditor does.
                // Transferring debt to a *different* creditor is unaffected, because that is a different
                // key in the tree; reducing an existing creditor's claim is not something the debtor can
                // do unilaterally.
                if note.amount_collected < existing_note.amount_collected {
                    return Err(NoteError::DebtDecreaseNotPermitted {
                        previous: existing_note.amount_collected,
                        requested: note.amount_collected,
                    });
                }
            }
            Err(NoteError::NotFound) => {}
            Err(e) => return Err(e),
        }

        // Prepare AVL tree key: the denomination-derived debt key
        let key = NoteKey::from_assets(issuer_pubkey, &note.recipient_pubkey, &note.denomination);
        let key_bytes = key.to_bytes();

        // Value is just the totalDebt (amount_collected) as 8-byte big-endian
        // This matches the contract spec: hash(A||B) -> totalDebt
        let value_bytes = note.amount_collected.to_be_bytes().to_vec();

        // Persist FIRST, then update the in-memory tree — same ordering and
        // rationale as `add_note` (issue #20 follow-up): a storage failure
        // leaves nothing changed; a tree failure leaves storage safely ahead
        // and sets the dirty flag so the tree is rebuilt before the next
        // digest update.
        self.storage.store_note(issuer_pubkey, &note_to_store)?;
        let mut key32 = [0u8; 32];
        key32.copy_from_slice(&key_bytes);
        self.record_key_insertion(&key32);
        if let Err(e) = self.avl_state.update(key_bytes, value_bytes) {
            self.tree_dirty = true;
            tracing::error!(
                "Note update stored but the live tree update failed; the tree is stale and will be rebuilt from storage before the next digest update: {:?}",
                e
            );
            return Err(NoteError::StorageError(e.to_string()));
        }
        self.update_state();
        Ok(())
    }

    /// Atomically move debt between two denominations of the same (issuer, recipient)
    /// pair: decrease the `from` edge to `from_new_total` and increase the `to`
    /// edge to `to_new_total` (specs/ergo/multi_collateral_reserves.md §10). The
    /// amounts moved are derived: `from_amount = current − from_new_total` and
    /// `to_amount = to_new_total − current`.
    ///
    /// TWO-PHASE (issue #17, `specs/ergo/exchange_atomicity.md`): only the
    /// from-edge decrease is applied here. The to-edge increase is STAGED in the
    /// `pending_exchanges` partition together with the issuer-signed to-edge note
    /// and the from-denomination reserve box id, and is applied by
    /// [`TrackerStateManager::process_staged_exchanges`] only after the decrease
    /// is confirmed in a tracker box and the reserve is verified unchanged.
    /// Applying both edges at once would let a creditor redeem the old from-edge
    /// total with a pre-built transaction AND collect the to-edge increase.
    ///
    /// SECURITY (S3 + issue #15 review N10): decreasing an edge is only
    /// permitted with the creditor's consent. Consent is a domain-separated
    /// exchange message — blake2b256("basis-exchange-v1") ‖ both edges' debt
    /// keys, pre- and post-totals ‖ timestamp ‖ tracker NFT id — signed by BOTH
    /// parties. The tracker reconstructs the message with the CURRENT totals as
    /// the pre-totals, so a signed exchange held while either edge moved no
    /// longer verifies, and a timestamp older than EXCHANGE_VALIDITY_WINDOW_MS
    /// is rejected outright. The exchange message is not a valid 80-byte note
    /// message, so the two consent signatures cannot be replayed as notes.
    /// `issuer_from_signature` / `issuer_to_signature` are the issuer's
    /// signatures over each edge's standard note message at its new total; they
    /// become the stored notes' signatures (needed for later redemption), so
    /// each is also a valid note message on its own (see TIMESTAMP).
    /// All four signatures are verified BEFORE any state changes.
    ///
    /// TIMESTAMP: it must end in 995 ms, the exchange residue
    /// [`EXCHANGE_TS_MS`] (`InvalidExchange` otherwise). `add_note` and
    /// `update_note` refuse that residue, so the issuer-signed to-edge note
    /// cannot be applied as an ordinary note by whoever holds it: not before
    /// the exchange is submitted, not while it is staged, and not after phase 2
    /// cancels it.
    ///
    /// ATOMICITY (issue #20): the staged record, the decreased from-edge note and
    /// its confirmation record are committed in one fjall batch — they land
    /// together or not at all, so a storage failure mid-exchange cannot leave the
    /// from-edge reduced without the exchange staged.
    #[allow(clippy::too_many_arguments)]
    pub fn exchange_debt(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        from_denomination: &DenomKey,
        from_new_total: u64,
        to_denomination: &DenomKey,
        to_new_total: u64,
        timestamp: u64,
        issuer_from_signature: &Signature,
        issuer_to_signature: &Signature,
        issuer_exchange_signature: &Signature,
        recipient_exchange_signature: &Signature,
        from_reserve_box_id: &str,
    ) -> Result<(), NoteError> {
        if from_denomination == to_denomination {
            return Err(NoteError::InvalidExchange(
                "from and to denominations must differ".to_string(),
            ));
        }
        // The exchange residue (issue #17): `add_note` refuses it, so the
        // issuer-signed to-edge note can only be applied by phase 2.
        if !is_exchange_timestamp(timestamp) {
            return Err(NoteError::InvalidExchange(format!(
                "exchange timestamp {} does not end in {} ms (the exchange timestamp residue)",
                timestamp, EXCHANGE_TS_MS
            )));
        }

        let current_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| NoteError::StorageError("Failed to get current time".to_string()))?
            .as_millis() as u64;
        if timestamp > current_time {
            return Err(NoteError::FutureTimestamp);
        }
        // N10: a signed exchange expires. Without a window a creditor could hold
        // a fully-signed exchange indefinitely and submit it whenever the edges
        // happen to drift back to the signed pre-totals.
        if current_time.saturating_sub(timestamp) > EXCHANGE_VALIDITY_WINDOW_MS {
            return Err(NoteError::InvalidExchange(format!(
                "exchange timestamp {} is older than the {} ms validity window",
                timestamp, EXCHANGE_VALIDITY_WINDOW_MS
            )));
        }

        // Only one staged exchange may be in flight per (issuer, recipient)
        // pair: a second staged exchange would compute its totals against the
        // pre-stage state of an edge another staged exchange is about to move.
        for (_, existing) in self.storage.get_all_pending_exchanges()? {
            if matches!(existing.status, PendingExchangeStatus::Staged)
                && existing.issuer_pubkey == *issuer_pubkey
                && existing.recipient_pubkey == *recipient_pubkey
            {
                return Err(NoteError::InvalidExchange(format!(
                    "another exchange for this issuer/recipient pair is already staged (from {} to {}); it resolves after the next tracker box commit",
                    existing.from_denomination.denomination_id(),
                    existing.to_denomination.denomination_id()
                )));
            }
        }

        // Resolve both edges.
        let from_note = self.lookup_note(issuer_pubkey, recipient_pubkey, from_denomination)?;
        let to_note_opt =
            self.get_note_optional(issuer_pubkey, recipient_pubkey, to_denomination)?;

        // The request carries absolute post-totals; the amounts moved are
        // derived from the CURRENT edge state. Because the exchange message
        // below is reconstructed with these same current totals as pre-totals,
        // an exchange signed against any other state fails verification (N10).
        let from_amount = from_note
            .amount_collected
            .checked_sub(from_new_total)
            .filter(|amount| *amount > 0)
            .ok_or_else(|| {
                NoteError::InvalidExchange(format!(
                    "from_new_total ({}) must be below the current from-edge total ({})",
                    from_new_total, from_note.amount_collected
                ))
            })?;
        // The edge cannot drop below what was already redeemed from it.
        if from_new_total < from_note.amount_redeemed {
            return Err(NoteError::InvalidExchange(format!(
                "exchange would lower the from-edge total ({}) below its already-redeemed amount ({})",
                from_new_total, from_note.amount_redeemed
            )));
        }
        let to_base_collected = to_note_opt.as_ref().map(|n| n.amount_collected);
        let to_amount = to_new_total
            .checked_sub(to_base_collected.unwrap_or(0))
            .filter(|amount| *amount > 0)
            .ok_or_else(|| {
                NoteError::InvalidExchange(format!(
                    "to_new_total ({}) must be above the current to-edge total ({})",
                    to_new_total,
                    to_base_collected.unwrap_or(0)
                ))
            })?;

        // The exchange must move both edges forward in time.
        if timestamp <= from_note.timestamp
            || to_note_opt
                .as_ref()
                .map(|n| timestamp <= n.timestamp)
                .unwrap_or(false)
        {
            return Err(NoteError::PastTimestamp);
        }

        // The tracker NFT binding must agree across both edges.
        let tracker_nft_id = from_note.tracker_nft_id;
        if let Some(to_note) = &to_note_opt {
            if to_note.tracker_nft_id != tracker_nft_id {
                return Err(NoteError::TrackerIdMismatch);
            }
        }

        // Contract range (B2): ErgoScript reads both amounts with signed
        // byteArrayToLong, so they must fit in i64.
        for (field, value) in [
            ("from_new_total", from_new_total),
            ("to_new_total", to_new_total),
        ] {
            if value > i64::MAX as u64 {
                return Err(NoteError::AmountExceedsContractRange { field, value });
            }
        }

        // Verify all four signatures BEFORE mutating anything (N10):
        // - the issuer's standard note-message signatures at each edge's new
        //   total (they become the stored notes' signatures);
        // - both parties' signatures over the domain-separated exchange
        //   message, reconstructed with the CURRENT totals as pre-totals, so
        //   the consent is bound to the exact state being exchanged.
        let msg_from = schnorr::signing_message(
            issuer_pubkey,
            recipient_pubkey,
            from_denomination,
            from_new_total,
            timestamp,
            &tracker_nft_id,
        );
        let msg_to = schnorr::signing_message(
            issuer_pubkey,
            recipient_pubkey,
            to_denomination,
            to_new_total,
            timestamp,
            &tracker_nft_id,
        );
        let msg_exchange = schnorr::exchange_signing_message(
            issuer_pubkey,
            recipient_pubkey,
            from_denomination,
            from_note.amount_collected,
            from_new_total,
            to_denomination,
            to_base_collected.unwrap_or(0),
            to_new_total,
            timestamp,
            &tracker_nft_id,
        );
        let verifier = SchnorrVerifier;
        for (sig, msg, key) in [
            (issuer_from_signature, &msg_from, issuer_pubkey),
            (issuer_to_signature, &msg_to, issuer_pubkey),
            (issuer_exchange_signature, &msg_exchange, issuer_pubkey),
            (
                recipient_exchange_signature,
                &msg_exchange,
                recipient_pubkey,
            ),
        ] {
            if verifier.verify_signature(sig, msg, key).is_err() {
                return Err(NoteError::InvalidSignature);
            }
        }

        // The signed to-edge note. Its `amount_redeemed` is carried forward from
        // the edge's CURRENT state at apply time (phase 2), in case a redemption
        // was recorded while the exchange was staged.
        let to_note_new = IouNote {
            recipient_pubkey: *recipient_pubkey,
            amount_collected: to_new_total,
            amount_redeemed: to_note_opt.as_ref().map(|n| n.amount_redeemed).unwrap_or(0),
            timestamp,
            signature: *issuer_to_signature,
            tracker_nft_id,
            denomination: *to_denomination,
        };

        // Phase 1 commits in ONE atomic storage batch (issue #20): the staged
        // record, the decreased from-edge note and its recomputed confirmation
        // record land together or not at all. If the commit fails, nothing —
        // storage, tree, confirmations — has changed, so no rollback is needed.
        let from_key = NoteKey::from_assets(issuer_pubkey, recipient_pubkey, from_denomination);
        let staged = PendingExchangeRecord {
            issuer_pubkey: *issuer_pubkey,
            recipient_pubkey: *recipient_pubkey,
            from_denomination: *from_denomination,
            from_old_total: from_note.amount_collected,
            from_new_total,
            to_denomination: *to_denomination,
            to_note: to_note_new,
            to_base_collected,
            reserve_box_id: from_reserve_box_id.to_string(),
            created_at: current_time,
            status: PendingExchangeStatus::Staged,
        };
        let from_note_new = IouNote {
            recipient_pubkey: *recipient_pubkey,
            amount_collected: from_new_total,
            amount_redeemed: from_note.amount_redeemed,
            timestamp,
            signature: *issuer_from_signature,
            tracker_nft_id,
            denomination: *from_denomination,
        };
        let new_confirmation = self.recomputed_confirmation(&from_key.key_hash, from_new_total);
        self.storage.commit_exchange_staged(
            issuer_pubkey,
            &staged,
            &from_note_new,
            &new_confirmation,
        )?;
        self.confirmations
            .insert(from_key.key_hash, new_confirmation);

        tracing::info!(
            "Exchange staged: from-edge {} decreased {} -> {} (−{}); to-edge {} increase {} -> {} (+{}) applies after the decrease is confirmed (issue #17)",
            from_denomination.denomination_id(),
            from_note.amount_collected,
            from_new_total,
            from_amount,
            to_denomination.denomination_id(),
            to_base_collected.unwrap_or(0),
            to_new_total,
            to_amount
        );

        // Recreate the live tree from storage in the persisted first-insertion
        // order (N2). The shape — and therefore the digest — is unchanged by the
        // exchange's timestamp move; this re-syncs values with storage after the
        // atomic exchange commit. A rebuild failure is not fatal: the previous
        // (valid) tree stays in place and the rebuild is retried before the next
        // digest update (issue #20).
        if let Err(e) = self.rebuild_tree_canonically() {
            tracing::error!(
                "Exchange committed but the live tree rebuild failed; retrying before the next digest update (issue #20): {:?}",
                e
            );
        }
        self.update_state();
        Ok(())
    }

    /// Recreate the live AVL tree from storage in the persisted
    /// first-insertion order (N2), replacing the current tree.
    ///
    /// The new tree is built separately and swapped in only on success
    /// (issue #20): on failure the previous, still-valid tree stays in place
    /// and `tree_dirty` is set so `update_state` retries the rebuild before
    /// publishing a digest. A half-rebuilt tree is never committed.
    fn rebuild_tree_canonically(&mut self) -> Result<(), NoteError> {
        #[cfg(test)]
        if self.fail_tree_rebuild {
            self.tree_dirty = true;
            return Err(NoteError::StorageError(
                "injected tree rebuild failure".to_string(),
            ));
        }
        let mut fresh = basis_trees::BasisAvlTree::new().map_err(|e| {
            NoteError::StorageError(format!("Failed to create fresh AVL tree: {:?}", e))
        })?;
        match self.populate_tree_from_storage(&mut fresh) {
            Ok(()) => {
                self.avl_state = fresh;
                self.tree_dirty = false;
                Ok(())
            }
            Err(e) => {
                self.tree_dirty = true;
                Err(e)
            }
        }
    }

    /// Compute the confirmation record for `key` as if its local value became
    /// `local_value`, without mutating anything. The exchange paths persist
    /// the result inside their atomic storage commit (issue #20) and update
    /// the in-memory map afterwards.
    fn recomputed_confirmation(&self, key: &NoteKeyBytes, local_value: u64) -> NoteConfirmation {
        let mut entry = self
            .confirmations
            .get(key)
            .cloned()
            .unwrap_or_else(NoteConfirmation::local_only);
        entry.status = if Some(local_value) == entry.confirmed_total_debt {
            NoteConfirmationStatus::Confirmed
        } else if Some(local_value) == entry.pending_total_debt {
            NoteConfirmationStatus::Pending
        } else {
            NoteConfirmationStatus::LocalOnly
        };
        entry
    }

    /// Evaluate an exchange's acceptance-policy check against the pre-mutation
    /// state and, on success, perform the exchange — atomically.
    ///
    /// Finding #8: the API layer must not evaluate the acceptance policy itself.
    /// Reading the notes there and mutating here leaves a window in which a
    /// concurrent exchange (or note creation) lands, so two requests can both
    /// pass against the same snapshot and together push the to-edge above the
    /// policy limit. Tracker commands are processed sequentially on one thread,
    /// so evaluating the check here — against the state this very call reads —
    /// and mutating immediately after closes that window.
    ///
    /// The closure carries the predicate and the reserve-collateral snapshot
    /// captured at request time (collateral can still move concurrently via the
    /// scanner, as with every other endpoint); the note state it receives is
    /// authoritative. `Err(reason)` aborts the exchange with
    /// [`NoteError::AcceptancePolicy`] and nothing is mutated.
    #[allow(clippy::too_many_arguments)]
    pub fn exchange_debt_checked(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        from_denomination: &DenomKey,
        from_new_total: u64,
        to_denomination: &DenomKey,
        to_new_total: u64,
        timestamp: u64,
        issuer_from_signature: &Signature,
        issuer_to_signature: &Signature,
        issuer_exchange_signature: &Signature,
        recipient_exchange_signature: &Signature,
        from_reserve_box_id: &str,
        acceptance_check: Option<ExchangeAcceptanceCheckFn>,
    ) -> Result<(), NoteError> {
        if let Some(check) = acceptance_check {
            let view = ExchangeAcceptanceView {
                to_note: self.get_note_optional(
                    issuer_pubkey,
                    recipient_pubkey,
                    to_denomination,
                )?,
                issuer_notes: self.get_issuer_notes(issuer_pubkey)?,
                confirmations: self.all_confirmations(),
            };
            if let Err(reason) = check(view) {
                return Err(NoteError::AcceptancePolicy(reason));
            }
        }
        self.exchange_debt(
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
        )
    }

    /// List staged exchanges for the tracker box updater's phase-2 pass
    /// (issue #17). The updater observes each record's reserve box on-chain and
    /// feeds the observations back through [`Self::process_staged_exchanges`].
    pub fn list_staged_exchanges(&self) -> Result<Vec<StagedExchangeInfo>, NoteError> {
        let mut out = Vec::new();
        for (key, record) in self.storage.get_all_pending_exchanges()? {
            if matches!(record.status, PendingExchangeStatus::Staged) {
                out.push(StagedExchangeInfo {
                    key,
                    reserve_box_id: record.reserve_box_id,
                });
            }
        }
        Ok(out)
    }

    /// Phase 2 of a two-phase exchange (issue #17): apply or cancel staged
    /// to-edge increases using the on-chain observations gathered by the
    /// tracker box updater.
    ///
    /// A staged exchange is applied only when all of the following hold:
    /// 1. The from-edge decrease is exactly what got committed
    ///    (`Confirmed` with `confirmed_total_debt == from_new_total`), so the
    ///    old from-edge note (signed for `from_old_total`) is dead on-chain.
    /// 2. The observed reserve box is still unspent. Any redemption, top-up, or
    ///    refund completion spends the reserve box, so a missing box is
    ///    conclusive evidence of an on-chain reserve action.
    /// 3. The observed reserve R5 digest equals the tracker's reserve-tree
    ///    digest for `(issuer, from_denomination)` — reported redemptions
    ///    advance both sides in lockstep, so a mismatch means an unreported
    ///    on-chain redemption drained the reserve during staging.
    /// 4. The to-edge base is unchanged, so applying the staged note cannot
    ///    lower an edge that grew meanwhile. The applied note carries the
    ///    to-edge's current `amount_redeemed` forward.
    /// 5. The staged to-note's signature re-verifies.
    ///
    /// Otherwise the exchange is cancelled with the reason persisted on the
    /// record (kept for observability; the from-edge decrease stays applied).
    /// Records without an observation are left staged (wait — the updater could
    /// not observe their reserve this cycle, e.g. a node error).
    pub fn process_staged_exchanges(
        &mut self,
        observations: &[ExchangeObservation],
    ) -> Result<ProcessedExchanges, NoteError> {
        let mut result = ProcessedExchanges::default();
        let staged = self.storage.get_all_pending_exchanges()?;

        for (key, mut record) in staged {
            if !matches!(record.status, PendingExchangeStatus::Staged) {
                continue;
            }
            let observation = observations.iter().find(|o| o.key == key);
            let decision = self.decide_staged_exchange(&key, &record, observation)?;
            match decision {
                StagedExchangeDecision::Wait => continue,
                StagedExchangeDecision::Apply => {
                    self.apply_staged_exchange(&key, &record)?;
                    result.applied += 1;
                }
                StagedExchangeDecision::Cancel(reason) => {
                    record.status = PendingExchangeStatus::Cancelled {
                        reason: reason.clone(),
                    };
                    self.storage.store_pending_exchange(&key, &record)?;
                    result.cancelled += 1;
                    tracing::error!(
                        "Staged exchange ({} -> {}) cancelled: {}",
                        record.from_denomination.denomination_id(),
                        record.to_denomination.denomination_id(),
                        reason
                    );
                }
            }
        }

        if result.applied > 0 || result.cancelled > 0 {
            self.update_state();
        }
        Ok(result)
    }

    /// Evaluate one staged exchange against the current confirmation state and
    /// the updater's on-chain observation.
    fn decide_staged_exchange(
        &self,
        key: &[u8; 32],
        record: &PendingExchangeRecord,
        observation: Option<&ExchangeObservation>,
    ) -> Result<StagedExchangeDecision, NoteError> {
        // 1. The from-edge decrease must be exactly what got committed.
        let confirmation = self.confirmations.get(key);
        let confirmed = match confirmation {
            Some(c) if c.status == NoteConfirmationStatus::Confirmed => c.confirmed_total_debt,
            _ => return Ok(StagedExchangeDecision::Wait),
        };
        match confirmed {
            Some(value) if value == record.from_new_total => {}
            Some(value) => {
                return Ok(StagedExchangeDecision::Cancel(format!(
                    "from-edge committed total is {} but the exchange decreased it to {}; the tracker state moved past the exchange",
                    value, record.from_new_total
                )))
            }
            None => return Ok(StagedExchangeDecision::Wait),
        }

        // 2./3. The reserve must still be unspent and its R5 digest must match
        // the tracker's reserve-tree digest for (issuer, from_denomination).
        let Some(observation) = observation else {
            return Ok(StagedExchangeDecision::Wait);
        };
        let Some(observed_digest) = observation.reserve_r5_digest else {
            return Ok(StagedExchangeDecision::Cancel(format!(
                "from-denomination reserve box {} is no longer unspent; an on-chain reserve action (redemption, top-up, or refund) occurred while the exchange was staged",
                record.reserve_box_id
            )));
        };
        let expected_digest =
            self.reserve_state_digest(&record.issuer_pubkey, &record.from_denomination);
        if observed_digest.to_vec() != expected_digest {
            return Ok(StagedExchangeDecision::Cancel(format!(
                "on-chain reserve R5 digest {} does not match the tracker's reserve-tree digest {}; an unreported on-chain redemption may have occurred while the exchange was staged",
                hex::encode(observed_digest),
                hex::encode(expected_digest)
            )));
        }

        // 4. The to-edge base must be unchanged; carry the current redeemed
        // amount forward.
        let current_to = self.get_note_optional(
            &record.issuer_pubkey,
            &record.recipient_pubkey,
            &record.to_denomination,
        )?;
        let base_unchanged = match (&record.to_base_collected, &current_to) {
            (None, None) => true,
            (Some(base), Some(note)) => note.amount_collected == *base,
            _ => false,
        };
        if !base_unchanged {
            return Ok(StagedExchangeDecision::Cancel(
                "the to-edge changed while the exchange was staged (a new note was issued on it); the staged increase no longer matches the agreed state".to_string(),
            ));
        }

        // 5. Re-verify the staged to-note's issuer signature.
        let msg_to = schnorr::signing_message(
            &record.issuer_pubkey,
            &record.recipient_pubkey,
            &record.to_denomination,
            record.to_note.amount_collected,
            record.to_note.timestamp,
            &record.to_note.tracker_nft_id,
        );
        let verifier = SchnorrVerifier;
        if verifier
            .verify_signature(&record.to_note.signature, &msg_to, &record.issuer_pubkey)
            .is_err()
        {
            return Ok(StagedExchangeDecision::Cancel(
                "staged to-edge note signature failed re-verification".to_string(),
            ));
        }

        Ok(StagedExchangeDecision::Apply)
    }

    /// Apply a staged exchange's to-edge increase (issue #17 phase 2).
    ///
    /// ATOMICITY (issue #20): the to-edge note, its index entries, its
    /// confirmation record and the staged record's removal commit in one fjall
    /// batch. On failure nothing is written, so the exchange stays staged and
    /// the apply is retried on the next confirmation cycle (previously a failed
    /// staged-record delete led to a spurious cancellation of an applied
    /// exchange).
    fn apply_staged_exchange(
        &mut self,
        key: &[u8; 32],
        record: &PendingExchangeRecord,
    ) -> Result<(), NoteError> {
        let current_to = self.get_note_optional(
            &record.issuer_pubkey,
            &record.recipient_pubkey,
            &record.to_denomination,
        )?;
        let mut to_note = record.to_note.clone();
        to_note.amount_redeemed = current_to.as_ref().map(|n| n.amount_redeemed).unwrap_or(0);

        let to_key = NoteKey::from_assets(
            &record.issuer_pubkey,
            &record.recipient_pubkey,
            &record.to_denomination,
        );
        let new_confirmation =
            self.recomputed_confirmation(&to_key.key_hash, to_note.amount_collected);
        self.storage.commit_exchange_apply(
            &record.issuer_pubkey,
            &to_note,
            &new_confirmation,
            key,
        )?;
        self.confirmations.insert(to_key.key_hash, new_confirmation);
        self.record_key_insertion(&to_key.key_hash);

        tracing::info!(
            "Staged exchange applied: to-edge {} increased to {} after the from-edge decrease was confirmed (issue #17)",
            record.to_denomination.denomination_id(),
            to_note.amount_collected
        );

        // Recreate the live tree from storage in the persisted first-insertion
        // order, which reproduces the current shape (N2), so this is a value
        // re-sync, not a shape change. Storage is already consistent; a rebuild
        // failure keeps the previous valid tree and is retried before the next
        // digest update (issue #20).
        if let Err(e) = self.rebuild_tree_canonically() {
            tracing::error!(
                "Staged exchange applied but the live tree rebuild failed; retrying before the next digest update (issue #20): {:?}",
                e
            );
        }
        Ok(())
    }

    /// List pending (staged or cancelled) exchanges, optionally filtered by
    /// issuer and/or recipient, for the `/exchanges/pending` endpoint.
    ///
    /// Cancelled records older than 30 days are pruned on access; applied
    /// records are deleted at apply time (the to-edge note's existence is the
    /// completion signal).
    pub fn list_pending_exchanges(
        &self,
        issuer: Option<&PubKey>,
        recipient: Option<&PubKey>,
    ) -> Result<Vec<([u8; 32], PendingExchangeRecord)>, NoteError> {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        const CANCELLED_RETENTION_MS: u64 = 30 * 24 * 60 * 60 * 1000;

        let mut out = Vec::new();
        for (key, record) in self.storage.get_all_pending_exchanges()? {
            if let Some(issuer) = issuer {
                if record.issuer_pubkey != *issuer {
                    continue;
                }
            }
            if let Some(recipient) = recipient {
                if record.recipient_pubkey != *recipient {
                    continue;
                }
            }
            if let PendingExchangeStatus::Cancelled { .. } = record.status {
                if now_ms.saturating_sub(record.created_at) > CANCELLED_RETENTION_MS {
                    let _ = self.storage.delete_pending_exchange(&key);
                    continue;
                }
            }
            out.push((key, record));
        }
        Ok(out)
    }

    /// Record that `amount_redeemed` was redeemed against an existing note.
    ///
    /// This is redemption accounting, NOT a debt update, so it deliberately bypasses
    /// `update_note`'s requirements:
    ///
    /// * `update_note` demands a strictly newer timestamp and a valid issuer signature, because it
    ///   represents a new signed note that changes the committed cumulative debt. A redemption
    ///   changes neither the debt nor the signature.
    /// * The timestamp is part of the signed message, so refreshing it here invalidated the stored
    ///   issuer signature and left the creditor's note unredeemable. It is now preserved exactly.
    /// * `amount_collected` -- the value committed in the AVL tree and checked by the contract --
    ///   is untouched, so no AVL write is needed.
    ///
    /// The cumulative redeemed amount may only grow; going backwards would let a caller reset a
    /// note's headroom and redeem the same debt again.
    pub fn record_redemption(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
        new_amount_redeemed: u64,
    ) -> Result<(), NoteError> {
        let mut note = self
            .lookup_note(issuer_pubkey, recipient_pubkey, denomination)
            .map_err(|_| NoteError::StorageError("note not found".to_string()))?;

        if new_amount_redeemed < note.amount_redeemed {
            return Err(NoteError::StorageError(format!(
                "cumulative redeemed amount cannot decrease (stored {}, requested {})",
                note.amount_redeemed, new_amount_redeemed
            )));
        }
        // Redeeming more than was ever recorded as owed would leave the note permanently unusable.
        if new_amount_redeemed > note.amount_collected {
            return Err(NoteError::AmountOverflow);
        }

        if new_amount_redeemed == note.amount_redeemed {
            return Ok(());
        }

        note.amount_redeemed = new_amount_redeemed;
        self.storage.store_note(issuer_pubkey, &note)
    }

    /// Get the total debt for a specific (issuer, receiver, denomination) triple
    /// from the AVL tree.
    /// Returns the cumulative debt amount (totalDebt) stored in the tracker's AVL tree
    pub fn get_total_debt(
        &self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<u64, NoteError> {
        let key = NoteKey::from_assets(issuer_pubkey, recipient_pubkey, denomination);
        let key_bytes = key.to_bytes();

        // Lookup value in AVL tree
        let value_bytes = self.avl_state.get(&key_bytes).ok_or_else(|| {
            NoteError::StorageError("Debt record not found in AVL tree".to_string())
        })?;

        // Convert 8-byte big-endian to u64
        if value_bytes.len() != 8 {
            return Err(NoteError::StorageError(
                "Invalid debt value format in AVL tree".to_string(),
            ));
        }

        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&value_bytes);
        Ok(u64::from_be_bytes(bytes))
    }

    /// Generate a tracker lookup proof for context var #8
    /// This proof verifies that totalDebt exists in the tracker's AVL tree.
    ///
    /// NOTE: this proof is generated against the LIVE local tree, which may
    /// contain notes not yet committed on-chain. It is suitable for informational
    /// endpoints (`GET /tracker/proof`) but NOT for redemption transactions:
    /// redemptions must use `generate_committed_tracker_lookup_proof`, which
    /// proves against the latest confirmed on-chain digest.
    pub fn generate_tracker_lookup_proof(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<TrackerLookupProof, NoteError> {
        let key = NoteKey::from_assets(issuer_pubkey, recipient_pubkey, denomination);
        let key_bytes = key.to_bytes();

        // Get the total debt value
        let total_debt = self.get_total_debt(issuer_pubkey, recipient_pubkey, denomination)?;

        // Generate AVL proof for the lookup of this specific key
        let (avl_proof, _returned_value) = self.avl_state.generate_lookup_proof(key_bytes.to_vec());

        Ok(TrackerLookupProof {
            key: key_bytes,
            value: total_debt.to_be_bytes().to_vec(),
            proof: avl_proof,
        })
    }

    /// The AVL root digest of the latest confirmed on-chain tracker box, if known.
    pub fn confirmed_digest(&self) -> Option<[u8; 33]> {
        self.confirmed_digest
    }

    /// Generate a tracker lookup proof for context var #8 against the COMMITTED
    /// on-chain state (the latest confirmed tracker box's R5), not the live tree.
    ///
    /// Redemption transactions must use this: the proof is verified on-chain
    /// against the tracker box's committed digest, so any note posted after the
    /// last commitment must not alter the proof's starting digest (issue #15 S6).
    ///
    /// The committed tree is rebuilt from the per-note `confirmed_total_debt`
    /// values in chronological order (same ordering as `rebuild_avl_tree`), and
    /// the rebuilt digest is asserted to equal the recorded confirmed digest.
    ///
    /// Returns `NoteError::NoteNotConfirmed` when the note has no confirmed value
    /// (i.e. it is not committed on-chain yet) and `NoteError::StorageError` when
    /// no confirmed on-chain digest is known or the rebuilt tree does not
    /// reproduce it.
    pub fn generate_committed_tracker_lookup_proof(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<TrackerLookupProof, NoteError> {
        let key = NoteKey::from_assets(issuer_pubkey, recipient_pubkey, denomination);
        let key_bytes = key.to_bytes();

        // The note being redeemed must be committed on-chain with a known value.
        let confirmation = self.get_confirmation(issuer_pubkey, recipient_pubkey, denomination);

        // Defense in depth for issue #17: a committed total GREATER than the
        // note's current local total means a consented debt decrease (exchange)
        // has not been committed yet. A redemption built against the committed
        // value would redeem more than the issuer currently owes on the edge,
        // which is exactly the double-pay the two-phase exchange prevents.
        // Checked before the status filter: right after an exchange the note's
        // status is `LocalOnly` (local != confirmed) while the stale committed
        // value is still what the chain would accept.
        if let Some(stale_committed) = confirmation
            .as_ref()
            .and_then(|c| c.confirmed_total_debt)
            .filter(|committed| {
                self.get_note_optional(issuer_pubkey, recipient_pubkey, denomination)
                    .map(|note| note.is_some_and(|n| *committed > n.amount_collected))
                    .unwrap_or(false)
            })
        {
            let local = self
                .get_note_optional(issuer_pubkey, recipient_pubkey, denomination)
                .ok()
                .flatten()
                .map(|n| n.amount_collected)
                .unwrap_or_default();
            tracing::warn!(
                "Committed proof requested for note {} -> {} with stale committed total {} > local {} (uncommitted exchange decrease)",
                hex::encode(issuer_pubkey),
                hex::encode(recipient_pubkey),
                stale_committed,
                local
            );
            return Err(NoteError::StaleCommittedDebt {
                committed: stale_committed,
                local,
            });
        }

        let confirmed_total_debt = confirmation
            .and_then(|c| {
                if c.status == NoteConfirmationStatus::Confirmed {
                    c.confirmed_total_debt
                } else {
                    None
                }
            })
            .ok_or_else(|| {
                tracing::warn!(
                    "Committed proof requested for unconfirmed note {} -> {}",
                    hex::encode(issuer_pubkey),
                    hex::encode(recipient_pubkey)
                );
                NoteError::NoteNotConfirmed
            })?;

        let confirmed_digest = self.confirmed_digest.ok_or_else(|| {
            NoteError::StorageError(
                "No confirmed on-chain tracker digest known yet; wait for the tracker box updater"
                    .to_string(),
            )
        })?;

        // Prove against the pinned snapshot of the committed tree (N2): the
        // exact (key, value) content in first-insertion order, captured when
        // the update was submitted and promoted on confirmation. Rebuilding
        // from per-note confirmed values in timestamp order does NOT reproduce
        // the on-chain tree — AVL+ shape depends on first-insertion order, so
        // a repeat payment or a backdated note silently broke every proof.
        let snapshot = self.committed_snapshot.clone().ok_or_else(|| {
            NoteError::StorageError(
                "No committed tracker tree snapshot known yet; wait for the tracker box updater"
                    .to_string(),
            )
        })?;
        if snapshot.digest != confirmed_digest {
            return Err(NoteError::StorageError(format!(
                "Committed tree digest mismatch: snapshot {} != confirmed on-chain {}",
                hex::encode(snapshot.digest),
                hex::encode(confirmed_digest)
            )));
        }
        // The confirmation record and the snapshot must agree on this note's
        // committed value; otherwise local metadata is inconsistent with the
        // chain and the proof would fail on-chain anyway.
        let committed_value = snapshot
            .entries
            .iter()
            .find(|(k, _)| k.as_slice() == key_bytes.as_slice())
            .map(|(_, v)| *v);
        if committed_value != Some(confirmed_total_debt) {
            return Err(NoteError::StorageError(format!(
                "Committed tree snapshot does not contain {} -> {} with the confirmed value",
                hex::encode(issuer_pubkey),
                hex::encode(recipient_pubkey)
            )));
        }

        let mut committed_tree = basis_trees::BasisAvlTree::new().map_err(|e| {
            NoteError::StorageError(format!("Failed to create committed AVL tree: {:?}", e))
        })?;
        for (key, value) in &snapshot.entries {
            committed_tree
                .update(key.to_vec(), value.to_be_bytes().to_vec())
                .map_err(|e| {
                    NoteError::StorageError(format!("Committed AVL tree rebuild failed: {:?}", e))
                })?;
        }

        // The replayed snapshot must reproduce the confirmed on-chain digest;
        // this can only fail if the persisted snapshot was corrupted.
        let rebuilt_digest = committed_tree.root_digest();
        if rebuilt_digest != confirmed_digest {
            return Err(NoteError::StorageError(format!(
                "Committed tree digest mismatch: rebuilt {} != confirmed on-chain {}",
                hex::encode(rebuilt_digest),
                hex::encode(confirmed_digest)
            )));
        }

        let (avl_proof, _returned_value) = committed_tree.generate_lookup_proof(key_bytes.to_vec());

        Ok(TrackerLookupProof {
            key: key_bytes,
            value: confirmed_total_debt.to_be_bytes().to_vec(),
            proof: avl_proof,
        })
    }

    /// Get or create the mutable reserve AVL tree for an (issuer, denomination) pair.
    /// Trees are created lazily so a fresh pair starts from the empty tree digest,
    /// matching a newly created reserve's R5.
    fn reserve_tree_mut(
        &mut self,
        issuer_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<&mut basis_trees::BasisAvlTree, NoteError> {
        match self
            .reserve_avl_states
            .entry((*issuer_pubkey, *denomination))
        {
            std::collections::hash_map::Entry::Occupied(e) => Ok(e.into_mut()),
            std::collections::hash_map::Entry::Vacant(e) => {
                let tree = basis_trees::BasisAvlTree::new().map_err(|e| {
                    NoteError::StorageError(format!(
                        "Failed to create reserve AVL tree for issuer: {:?}",
                        e
                    ))
                })?;
                Ok(e.insert(tree))
            }
        }
    }

    /// Get the already_redeemed amount for a specific (issuer, receiver) edge from the
    /// reserve AVL tree of the given denomination.
    /// Returns the cumulative redeemed amount stored in the reserve's AVL tree
    pub fn get_already_redeemed(
        &self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<u64, NoteError> {
        let key = NoteKey::from_keys(issuer_pubkey, recipient_pubkey);
        let key_bytes = key.to_bytes();

        let reserve_tree = match self
            .reserve_avl_states
            .get(&(*issuer_pubkey, *denomination))
        {
            Some(tree) => tree,
            None => return Ok(0u64), // Fresh pair: no reserve tree yet, first redemption.
        };

        // Lookup value in issuer's reserve AVL tree
        let value_bytes = match reserve_tree.get(&key_bytes) {
            Some(bytes) => bytes,
            None => return Ok(0u64), // First redemption - no already_redeemed amount
        };

        // Value format: timestamp (8 bytes BE) || redeemedAmount (8 bytes BE) = 16 bytes total
        if value_bytes.len() != 16 {
            return Err(NoteError::StorageError(format!(
                "Invalid reserve tree value format: expected 16 bytes (timestamp || redeemedAmount), got {}",
                value_bytes.len()
            )));
        }

        let mut redeemed_bytes = [0u8; 8];
        redeemed_bytes.copy_from_slice(&value_bytes[8..16]);
        Ok(u64::from_be_bytes(redeemed_bytes))
    }

    /// Generate a reserve lookup proof for context var #7
    /// This proof verifies that already_redeemed exists in the reserve's AVL tree
    /// Returns None proof for first redemption (no lookup proof needed)
    pub fn generate_reserve_lookup_proof(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<ReserveLookupProof, NoteError> {
        // Reserve-tree content keys are denomination-free (blake2b256(owner ‖ receiver))
        // in both contracts; only which tree is chosen is namespaced.
        let key = NoteKey::from_keys(issuer_pubkey, recipient_pubkey);
        let key_bytes = key.to_bytes();

        // Get the already_redeemed value
        let already_redeemed =
            self.get_already_redeemed(issuer_pubkey, recipient_pubkey, denomination)?;

        // For first redemption, no lookup proof is needed (per spec)
        let is_first_redemption = already_redeemed == 0;

        // Value: timestamp (8 bytes BE) || already_redeemed (8 bytes BE) = 16 bytes
        let mut value_bytes = Vec::with_capacity(16);
        // For lookup, use the stored timestamp if available; otherwise 0 for first redemption.
        // The persistent tree stores timestamp || already_redeemed, so retrieve the actual value.
        let reserve_tree = match self
            .reserve_avl_states
            .get(&(*issuer_pubkey, *denomination))
        {
            Some(tree) => tree,
            None => {
                // Fresh issuer: value is 0 || already_redeemed.
                value_bytes.extend_from_slice(&0u64.to_be_bytes());
                value_bytes.extend_from_slice(&already_redeemed.to_be_bytes());
                return Ok(ReserveLookupProof {
                    key: key_bytes,
                    value: value_bytes,
                    proof: None, // Omitted for first redemption
                });
            }
        };
        let stored_value = reserve_tree.get(&key_bytes).unwrap_or_else(|| {
            let mut empty_value = vec![0u8; 8]; // timestamp = 0
            empty_value.extend_from_slice(&already_redeemed.to_be_bytes());
            empty_value
        });
        if stored_value.len() == 16 {
            value_bytes.extend_from_slice(&stored_value);
        } else {
            // Fallback for old-format entries or first redemption: 0 timestamp
            value_bytes.extend_from_slice(&0u64.to_be_bytes());
            value_bytes.extend_from_slice(&already_redeemed.to_be_bytes());
        }

        if is_first_redemption {
            Ok(ReserveLookupProof {
                key: key_bytes,
                value: value_bytes,
                proof: None, // Omitted for first redemption
            })
        } else {
            // Generate AVL proof for the lookup of this specific key from the pair's tree
            let reserve_tree = match self
                .reserve_avl_states
                .get_mut(&(*issuer_pubkey, *denomination))
            {
                Some(tree) => tree,
                None => {
                    // No tree means no prior redemptions; this should have been a first redemption.
                    return Ok(ReserveLookupProof {
                        key: key_bytes,
                        value: value_bytes,
                        proof: None,
                    });
                }
            };
            let (avl_proof, _returned_value) =
                reserve_tree.generate_lookup_proof(key_bytes.to_vec());

            Ok(ReserveLookupProof {
                key: key_bytes,
                value: value_bytes,
                proof: Some(avl_proof),
            })
        }
    }

    /// Generate a reserve insert proof for context var #5 and return updated tree digest for R5.
    ///
    /// This operates on a temporary clone of the reserve AVL tree so that proof generation
    /// is idempotent and does not mutate the persistent tracker state. The persistent tree
    /// is only updated when `update_already_redeemed` is called after a successful on-chain
    /// redemption.
    ///
    /// Value format: timestamp (8 bytes BE) || already_redeemed (8 bytes BE) = 16 bytes total
    ///
    /// # Returns
    /// * `(insert_proof, updated_tree_digest)` - Proof bytes and serialized tree digest
    pub fn generate_reserve_insert_proof(
        &self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
        timestamp: u64,
        new_already_redeemed: u64,
    ) -> Result<(Vec<u8>, Vec<u8>), NoteError> {
        let key = NoteKey::from_keys(issuer_pubkey, recipient_pubkey);
        let key_bytes = key.to_bytes();
        // Value: timestamp (8 bytes BE) || already_redeemed (8 bytes BE)
        let mut value_bytes = Vec::with_capacity(16);
        value_bytes.extend_from_slice(&timestamp.to_be_bytes());
        value_bytes.extend_from_slice(&new_already_redeemed.to_be_bytes());

        // Use the (issuer, denomination) reserve tree (or an empty one if this is the
        // first redemption for the pair). The proof's starting digest must match the
        // on-chain reserve R5.
        let reserve_tree = match self
            .reserve_avl_states
            .get(&(*issuer_pubkey, *denomination))
        {
            Some(tree) => tree,
            None => {
                // Fresh issuer: generate proof against an empty tree.
                let empty_tree = basis_trees::BasisAvlTree::new().map_err(|e| {
                    NoteError::StorageError(format!(
                        "Failed to create empty reserve tree for issuer: {:?}",
                        e
                    ))
                })?;
                let (insert_proof, updated_digest) = empty_tree
                    .generate_insert_proof(key_bytes, value_bytes)
                    .map_err(|e| {
                        NoteError::StorageError(format!(
                            "Reserve AVL tree insert proof failed: {}",
                            e
                        ))
                    })?;
                return Ok((insert_proof, updated_digest.to_vec()));
            }
        };

        // Use the non-mutating proof generator so repeated calls return the same proof.
        let (insert_proof, updated_digest) = reserve_tree
            .generate_insert_proof(key_bytes, value_bytes)
            .map_err(|e| {
                NoteError::StorageError(format!("Reserve AVL tree insert proof failed: {}", e))
            })?;

        Ok((insert_proof, updated_digest.to_vec()))
    }

    /// Current reserve AVL tree root digest (33 bytes) for the given (issuer, denomination)
    /// pair. The on-chain reserve box being spent must have exactly this R5 digest for the
    /// insert proof to verify on-chain.
    pub fn reserve_state_digest(&self, issuer_pubkey: &PubKey, denomination: &DenomKey) -> Vec<u8> {
        match self
            .reserve_avl_states
            .get(&(*issuer_pubkey, *denomination))
        {
            Some(tree) => tree.root_digest().to_vec(),
            None => {
                // Fresh issuer: return the empty-tree digest.
                basis_trees::BasisAvlTree::new()
                    .map(|t| t.root_digest().to_vec())
                    .unwrap_or_else(|_| vec![0u8; 33])
            }
        }
    }

    /// Apply a reserve AVL tree update in memory without writing to the journal.
    /// Used during journal replay on startup.
    fn apply_reserve_avl_update(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
        timestamp: u64,
        already_redeemed: u64,
    ) -> Result<(), NoteError> {
        let reserve_tree = self.reserve_tree_mut(issuer_pubkey, denomination)?;
        let key = NoteKey::from_keys(issuer_pubkey, recipient_pubkey);
        let key_bytes = key.to_bytes();
        let mut value_bytes = Vec::with_capacity(16);
        value_bytes.extend_from_slice(&timestamp.to_be_bytes());
        value_bytes.extend_from_slice(&already_redeemed.to_be_bytes());

        reserve_tree
            .update(key_bytes, value_bytes)
            .map_err(|e| NoteError::StorageError(format!("Reserve AVL tree update failed: {}", e)))
    }

    /// Rebuild per-(issuer, denomination) reserve AVL trees from the persisted journal.
    /// This must be called after `rebuild_avl_tree` so the note keys exist, but
    /// it only operates on the reserve trees, not the note tracker tree.
    pub fn rebuild_reserve_avl_trees(&mut self) -> Result<(), NoteError> {
        tracing::info!("Rebuilding reserve AVL trees from journal...");

        let updates = self.storage.iter_reserve_avl_updates().map_err(|e| {
            NoteError::StorageError(format!("Failed to read reserve AVL journal: {:?}", e))
        })?;

        if updates.is_empty() {
            tracing::info!("No reserve AVL journal entries found");
            return Ok(());
        }

        tracing::info!("Replaying {} reserve AVL journal entries...", updates.len());

        for (issuer_pubkey, note_key, denomination, timestamp, already_redeemed, recipient) in
            updates
        {
            // The recipient pubkey is embedded in v2 journal entries (issue #15 review N14:
            // chain-observed redemptions may reference notes the tracker never stored). Legacy
            // entries recover it from the stored note via the denomination-derived note key.
            let recipient_pubkey = match recipient {
                Some(pk) => pk,
                None => {
                    let note = match self.storage.get_note_by_key(&note_key)? {
                        Some(note) => note,
                        None => {
                            tracing::warn!(
                                "Reserve AVL journal references unknown note key {}; skipping",
                                hex::encode(note_key.to_bytes())
                            );
                            continue;
                        }
                    };
                    note.recipient_pubkey
                }
            };

            if let Err(e) = self.apply_reserve_avl_update(
                &issuer_pubkey,
                &recipient_pubkey,
                &denomination,
                timestamp,
                already_redeemed,
            ) {
                tracing::warn!(
                    "Failed to replay reserve AVL update for issuer {}: {:?}",
                    hex::encode(issuer_pubkey),
                    e
                );
            }
        }

        tracing::info!("Reserve AVL trees rebuilt successfully");
        Ok(())
    }

    /// Update the already_redeemed amount in the (issuer, denomination) reserve AVL tree.
    /// Called after a successful redemption to prevent double-spending.
    /// Value format: timestamp (8 bytes BE) || already_redeemed (8 bytes BE) = 16 bytes total
    pub fn update_already_redeemed(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
        timestamp: u64,
        already_redeemed: u64,
    ) -> Result<(), NoteError> {
        self.apply_reserve_avl_update(
            issuer_pubkey,
            recipient_pubkey,
            denomination,
            timestamp,
            already_redeemed,
        )?;

        // Persist the update so the reserve tree can be rebuilt after a restart.
        self.storage.append_reserve_avl_update(
            issuer_pubkey,
            recipient_pubkey,
            denomination,
            timestamp,
            already_redeemed,
        )
    }

    /// Rebuild the reserve AVL tree for one (issuer, denomination) pair from the persisted
    /// journal, using the same entry-resolution rules as startup replay (embedded recipient
    /// for v2 entries, note lookup for legacy ones, unknown keys skipped).
    fn replay_reserve_journal_for(
        &self,
        issuer_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<basis_trees::BasisAvlTree, NoteError> {
        let mut tree = basis_trees::BasisAvlTree::new().map_err(|e| {
            NoteError::StorageError(format!("Failed to create reserve AVL tree: {:?}", e))
        })?;
        for (issuer, note_key, denom, timestamp, already_redeemed, recipient) in self
            .storage
            .iter_reserve_avl_updates()
            .map_err(|e| NoteError::StorageError(format!("Failed to read journal: {:?}", e)))?
        {
            if &issuer != issuer_pubkey || &denom != denomination {
                continue;
            }
            let recipient_pubkey = match recipient {
                Some(pk) => pk,
                None => match self.storage.get_note_by_key(&note_key)? {
                    Some(note) => note.recipient_pubkey,
                    None => continue,
                },
            };
            let key = NoteKey::from_keys(&issuer, &recipient_pubkey);
            let mut value_bytes = Vec::with_capacity(16);
            value_bytes.extend_from_slice(&timestamp.to_be_bytes());
            value_bytes.extend_from_slice(&already_redeemed.to_be_bytes());
            tree.update(key.to_bytes(), value_bytes).map_err(|e| {
                NoteError::StorageError(format!("Reserve AVL journal replay failed: {}", e))
            })?;
        }
        Ok(tree)
    }

    /// Apply chain-observed redemption ops to the (issuer, denomination) reserve tree,
    /// staged and verified against the on-chain R5 digest before anything is swapped in
    /// (issue #15 review N14: re-sync the reserve-tree mirror from confirmed chain spends).
    ///
    /// The staged tree starts from the pair's replayed journal (`Mirror`) or from the empty
    /// tree (`Genesis`, dropping phantom optimistic updates that never confirmed). Each op is
    /// applied read-modify-write — new already_redeemed = current + `redeemed_delta` — which
    /// reproduces the on-chain cumulative values as long as the sync point is correct. The
    /// live tree and journal are only touched after the staged root digest equals
    /// `expected_digest`.
    pub fn apply_chain_reserve_ops(
        &mut self,
        issuer_pubkey: &PubKey,
        denomination: &DenomKey,
        ops: &[ChainReserveOp],
        sync_point: ReserveSyncPoint,
        expected_digest: [u8; 33],
    ) -> Result<(), NoteError> {
        let mut staged = match sync_point {
            ReserveSyncPoint::Genesis => basis_trees::BasisAvlTree::new().map_err(|e| {
                NoteError::StorageError(format!("Failed to create reserve AVL tree: {:?}", e))
            })?,
            ReserveSyncPoint::Mirror => {
                self.replay_reserve_journal_for(issuer_pubkey, denomination)?
            }
        };

        let mut journal_entries: Vec<(PubKey, u64, u64)> = Vec::with_capacity(ops.len());
        for op in ops {
            let key = NoteKey::from_keys(issuer_pubkey, &op.recipient_pubkey);
            let current = match staged.get(&key.to_bytes()) {
                Some(value) if value.len() == 16 => {
                    u64::from_be_bytes(value[8..16].try_into().unwrap())
                }
                Some(_) => {
                    return Err(NoteError::StorageError(
                        "Malformed reserve tree value during chain sync".to_string(),
                    ))
                }
                None => 0,
            };
            let new_redeemed = current.checked_add(op.redeemed_delta).ok_or_else(|| {
                NoteError::StorageError("Chain redemption amount overflow".to_string())
            })?;
            let mut value_bytes = Vec::with_capacity(16);
            value_bytes.extend_from_slice(&op.timestamp.to_be_bytes());
            value_bytes.extend_from_slice(&new_redeemed.to_be_bytes());
            staged.update(key.to_bytes(), value_bytes).map_err(|e| {
                NoteError::StorageError(format!("Reserve AVL chain sync failed: {}", e))
            })?;
            journal_entries.push((op.recipient_pubkey, op.timestamp, new_redeemed));
        }

        if staged.root_digest() != expected_digest {
            return Err(NoteError::StorageError(format!(
                "Chain sync of reserve tree for issuer {} did not reproduce the on-chain \
                 digest (staged {:?}, expected {:?}); local state left unchanged",
                hex::encode(issuer_pubkey),
                staged.root_digest(),
                expected_digest
            )));
        }

        // Verified: make it persistent state. Genesis replaces the pair's journal so
        // phantom entries do not survive a restart; both modes then append the new ops.
        if sync_point == ReserveSyncPoint::Genesis {
            self.storage
                .remove_reserve_avl_journal_entries_for(issuer_pubkey, denomination)?;
        }
        for (recipient, timestamp, already_redeemed) in &journal_entries {
            self.storage.append_reserve_avl_update(
                issuer_pubkey,
                recipient,
                denomination,
                *timestamp,
                *already_redeemed,
            )?;
        }
        self.reserve_avl_states
            .insert((*issuer_pubkey, *denomination), staged);
        Ok(())
    }

    /// Generate proof for a specific note
    pub fn generate_proof(
        &mut self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<NoteProof, NoteError> {
        let key = NoteKey::from_assets(issuer_pubkey, recipient_pubkey, denomination);
        let key_bytes = key.to_bytes();

        // Generate a lookup proof for the key in the AVL tree
        // This captures the path to the key, which can be verified against the root digest
        let (avl_proof, _value) = self.avl_state.generate_lookup_proof(key_bytes.to_vec());

        // Lookup the note to include in proof
        let note = self.lookup_note(issuer_pubkey, recipient_pubkey, denomination)?;

        Ok(NoteProof {
            note,
            avl_proof,
            operations: Vec::new(),
        })
    }

    /// Lookup a note by issuer, recipient and denomination
    pub fn lookup_note(
        &self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<IouNote, NoteError> {
        self.storage
            .get_note(issuer_pubkey, recipient_pubkey, denomination)?
            .ok_or(NoteError::NotFound)
    }

    /// Look up a note by issuer, recipient and denomination, returning `Ok(None)`
    /// when it does not exist (unlike `lookup_note`, which errors on missing notes).
    pub fn get_note_optional(
        &self,
        issuer_pubkey: &PubKey,
        recipient_pubkey: &PubKey,
        denomination: &DenomKey,
    ) -> Result<Option<IouNote>, NoteError> {
        self.storage
            .get_note(issuer_pubkey, recipient_pubkey, denomination)
    }

    /// Get all notes for a specific issuer
    pub fn get_issuer_notes(&self, issuer_pubkey: &PubKey) -> Result<Vec<IouNote>, NoteError> {
        self.storage.get_issuer_notes(issuer_pubkey)
    }

    /// Get all notes for a specific recipient
    pub fn get_recipient_notes(
        &self,
        recipient_pubkey: &PubKey,
    ) -> Result<Vec<IouNote>, NoteError> {
        self.storage.get_recipient_notes(recipient_pubkey)
    }

    /// Get all notes for a specific recipient with issuer information
    pub fn get_recipient_notes_with_issuer(
        &self,
        recipient_pubkey: &PubKey,
    ) -> Result<Vec<(PubKey, IouNote)>, NoteError> {
        self.storage
            .get_recipient_notes_with_issuer(recipient_pubkey)
    }

    /// Get all notes in the tracker
    pub fn get_all_notes(&self) -> Result<Vec<IouNote>, NoteError> {
        self.storage.get_all_notes()
    }

    /// Get all notes in the tracker with issuer information
    pub fn get_all_notes_with_issuer(&self) -> Result<Vec<(PubKey, IouNote)>, NoteError> {
        self.storage.get_all_notes_with_issuer()
    }

    /// Update the current state with latest AVL tree root
    fn update_state(&mut self) {
        if self.tree_dirty {
            // The live tree is stale relative to storage (a rebuild failed
            // after an atomic exchange commit, issue #20). Retry the rebuild
            // before publishing a digest; while it keeps failing, the last
            // valid tree's digest is kept — a liveness delay, never a
            // half-applied state.
            let _ = self.rebuild_tree_canonically();
        }
        self.current_state.avl_root_digest = self.avl_state.root_digest();
        // Update timestamp would be set to current time in real implementation
        self.current_state.last_update_timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        // N2: cache a snapshot of the tree behind every new digest, so
        // `mark_notes_pending` can honor a digest that was read before
        // concurrent note posts moved the live tree on.
        let digest = self.current_state.avl_root_digest;
        if self.recent_snapshots.back().map(|s| s.digest) != Some(digest) {
            let snapshot = self.capture_live_snapshot();
            self.recent_snapshots.push_back(snapshot);
            while self.recent_snapshots.len() > MAX_RECENT_TREE_SNAPSHOTS {
                self.recent_snapshots.pop_front();
            }
        }
    }

    /// Record the first insertion of a tracker tree key and persist the
    /// insertion order, so rebuilds replay the same tree shape (N2).
    fn record_key_insertion(&mut self, key: &NoteKeyBytes) {
        if self.known_tree_keys.insert(*key) {
            self.insertion_order.push(*key);
            if let Err(e) = self
                .storage
                .store_tracker_insertion_order(&self.insertion_order)
            {
                tracing::error!("Failed to persist tracker insertion order: {:?}", e);
            }
        }
    }

    /// Snapshot the live tree: every (key, totalDebt) in first-insertion
    /// order, tagged with the current root digest.
    fn capture_live_snapshot(&self) -> TreeSnapshot {
        let mut entries = Vec::with_capacity(self.insertion_order.len());
        for key in &self.insertion_order {
            if let Some(value_bytes) = self.avl_state.get(key) {
                if value_bytes.len() == 8 {
                    let mut arr = [0u8; 8];
                    arr.copy_from_slice(&value_bytes);
                    entries.push((*key, u64::from_be_bytes(arr)));
                }
            }
        }
        TreeSnapshot {
            digest: self.current_state.avl_root_digest,
            entries,
        }
    }

    /// Find the tree snapshot behind `digest`: the pinned in-flight update,
    /// the recent live-tree cache, or the live tree itself when it still
    /// matches. Errors when the digest is unknown or stale — the caller's
    /// transaction would commit a tree we can no longer reconstruct.
    fn snapshot_for_digest(&mut self, digest: &[u8; 33]) -> Result<TreeSnapshot, NoteError> {
        if let Some(pending) = &self.pending_snapshot {
            if &pending.digest == digest {
                return Ok(pending.clone());
            }
        }
        if let Some(snapshot) = self.recent_snapshots.iter().find(|s| &s.digest == digest) {
            return Ok(snapshot.clone());
        }
        if &self.current_state.avl_root_digest == digest {
            return Ok(self.capture_live_snapshot());
        }
        Err(NoteError::StorageError(format!(
            "No tree snapshot for digest {}: the live tree has moved on",
            hex::encode(digest)
        )))
    }

    /// Pin the current live tree as the content of the next tracker box
    /// update and return its digest. The updater calls this immediately
    /// before building and submitting the update transaction, so the
    /// submitted digest and the snapshot `mark_notes_pending` /
    /// `confirm_pending_notes` later use come from one tracker-thread step
    /// (issue #15 follow-up N2).
    pub fn prepare_tracker_update(&mut self) -> Result<[u8; 33], NoteError> {
        self.update_state();
        let snapshot = self.capture_live_snapshot();
        let digest = snapshot.digest;
        self.pending_snapshot = Some(snapshot);
        Ok(digest)
    }

    /// Get the current tracker state
    pub fn get_state(&self) -> &TrackerState {
        &self.current_state
    }
}

impl TrackerStateManager {
    /// Find the reserve box ID for an issuer and denomination using key matching
    pub fn find_reserve_box_id_for_issuer(
        &self,
        issuer_pubkey_hex: &str,
        denomination: &DenomKey,
        reserve_tracker: &ReserveTracker,
    ) -> Result<String, NoteError> {
        // Get all reserves from the reserve tracker
        let all_reserves = reserve_tracker.get_all_reserves();

        // Since we now strip the 0x07 prefix when reading from registers,
        // we can do a direct match (with normalization for any remaining edge cases)
        for reserve in all_reserves {
            if (issuer_pubkey_hex == reserve.owner_pubkey
                || normalize_public_key(issuer_pubkey_hex)
                    == normalize_public_key(&reserve.owner_pubkey))
                && reserve.denomination().as_ref() == Some(denomination)
            {
                return Ok(reserve.box_id);
            }
        }

        // If no matching reserve is found, return an error
        Err(NoteError::StorageError(format!(
            "No reserve found for issuer {} in denomination {}",
            issuer_pubkey_hex,
            denomination.denomination_id()
        )))
    }
}

impl IouNote {
    /// Create a new IOU note
    pub fn new(
        recipient_pubkey: PubKey,
        amount_collected: u64,
        amount_redeemed: u64,
        timestamp: u64,
        signature: Signature,
        tracker_nft_id: [u8; 32],
        denomination: DenomKey,
    ) -> Self {
        Self {
            recipient_pubkey,
            amount_collected,
            amount_redeemed,
            timestamp,
            signature,
            tracker_nft_id,
            denomination,
        }
    }

    /// Get the current outstanding debt (collected - redeemed)
    pub fn outstanding_debt(&self) -> u64 {
        self.amount_collected.saturating_sub(self.amount_redeemed)
    }

    /// Check if the note is fully redeemed
    pub fn is_fully_redeemed(&self) -> bool {
        self.amount_collected == self.amount_redeemed
    }

    /// Create and sign a new IOU note
    ///
    /// Message format: debtKey || totalDebt || timestamp || trackerNftId (80 bytes)
    /// where debtKey is the denomination-derived debt-tree key (`DenomKey::debt_key`)
    pub fn create_and_sign(
        recipient_pubkey: PubKey,
        amount_collected: u64,
        _timestamp: u64, // Kept for API compatibility but not used in signing message
        issuer_secret_key: &[u8; 32],
        tracker_nft_id: &[u8; 32],
        denomination: DenomKey,
    ) -> Result<Self, NoteError> {
        use secp256k1::{Secp256k1, SecretKey};

        let secp = Secp256k1::new();

        // Parse the secret key
        let secret_key =
            SecretKey::from_slice(issuer_secret_key).map_err(|_| NoteError::InvalidSignature)?;

        // Generate the corresponding public key
        let public_key = secp256k1::PublicKey::from_secret_key(&secp, &secret_key);
        let issuer_pubkey = public_key.serialize();

        // Generate the signing message: debtKey || totalDebt || timestamp || trackerNftId
        let message = schnorr::signing_message(
            &issuer_pubkey,
            &recipient_pubkey,
            &denomination,
            amount_collected,
            _timestamp,
            tracker_nft_id,
        );

        // Use the chaincash-rs approach for Schnorr signing
        let signature =
            schnorr::schnorr_sign(&message, &secret_key.secret_bytes(), &issuer_pubkey)?;

        Ok(Self {
            recipient_pubkey,
            amount_collected,
            amount_redeemed: 0, // Start with no redemptions
            timestamp: _timestamp,
            signature,
            tracker_nft_id: *tracker_nft_id,
            denomination,
        })
    }

    /// Generate the message that should be signed following the Basis protocol specification.
    ///
    /// message = debtKey || longToByteArray(totalDebt) || longToByteArray(timestamp) || trackerNftId
    ///
    /// Total: 80 bytes
    ///
    /// # Arguments
    /// * `owner_pubkey` - Reserve owner's public key (the issuer of the IOU note)
    pub fn signing_message(&self, owner_pubkey: &PubKey) -> Vec<u8> {
        crate::schnorr::signing_message(
            owner_pubkey,
            &self.recipient_pubkey,
            &self.denomination,
            self.amount_collected,
            self.timestamp,
            &self.tracker_nft_id,
        )
    }

    /// Verify the signature against an issuer public key using Schnorr signature verification
    /// This follows the chaincash-rs approach for Schnorr signature verification
    pub fn verify_signature(&self, issuer_pubkey: &PubKey) -> Result<(), NoteError> {
        let message = self.signing_message(issuer_pubkey);

        // Use the canonical Schnorr verification from basis_core
        let verifier = SchnorrVerifier;
        match verifier.verify_signature(&self.signature, &message, issuer_pubkey) {
            Ok(()) => Ok(()),
            Err(basis_core::traits::CryptoError::InvalidSignature) => {
                Err(NoteError::InvalidSignature)
            }
            Err(basis_core::traits::CryptoError::InvalidPublicKey) => {
                Err(NoteError::InvalidSignature)
            }
            Err(basis_core::traits::CryptoError::InvalidSignatureFormat) => {
                Err(NoteError::InvalidSignature)
            }
            Err(basis_core::traits::CryptoError::InternalError(_)) => {
                Err(NoteError::InvalidSignature)
            }
        }
    }

    /// Get the recipient public key as a hex-encoded string
    pub fn recipient_pubkey_hex(&self) -> String {
        hex::encode(self.recipient_pubkey)
    }
}

/// Blake2b256 hash function for cryptographic hashing
pub fn blake2b256_hash(data: &[u8]) -> [u8; 32] {
    use blake2::{Blake2b, Digest};
    use generic_array::typenum::U32;
    let mut hasher = Blake2b::<U32>::new();
    hasher.update(data);
    let result = hasher.finalize();
    result[..32]
        .try_into()
        .expect("Blake2b should produce at least 32 bytes")
}

/// Normalize public key representations to handle different Ergo register formats.
/// This function exists for backward compatibility and handles any remaining edge cases
/// where public keys may still have prefixes that weren't stripped at source.
pub fn normalize_public_key(pubkey_hex: &str) -> String {
    // Since we now strip the 0x07 prefix when reading from registers,
    // this function mainly exists for backward compatibility
    // and handles any remaining edge cases
    let pubkey_bytes = match hex::decode(pubkey_hex) {
        Ok(bytes) => bytes,
        Err(_) => return pubkey_hex.to_string(), // Return original if invalid hex
    };

    if pubkey_bytes.is_empty() {
        return pubkey_hex.to_string();
    }

    // If it starts with 07 (GroupElement), it's likely a prefixed version
    // where the actual public key starts from the 2nd byte
    // This handles any remaining cases where prefix wasn't stripped at source
    if pubkey_bytes[0] == 0x07 && pubkey_bytes.len() >= 34 {
        // Extract the actual public key (33 bytes after the 0x07 prefix)
        let actual_pubkey = &pubkey_bytes[1..34]; // 33 bytes after the prefix
        hex::encode(actual_pubkey)
    } else {
        // For standard formats, return as is
        pubkey_hex.to_string()
    }
}

// Re-export reserve tracker types
pub use reserve_tracker::{ExtendedReserveInfo, ReserveTracker, ReserveTrackerError};

// Re-export denomination types
pub use basis_core::types::{debt_tree_key, DenomKey, DenomKeyParseError};

// Re-export ergo scanner types
pub use ergo_scanner::{
    create_default_scanner, start_scanner, ErgoBox, NodeConfig, ReserveEvent, ScanType,
    ScannerError, ServerState,
};

// Re-export redemption types
pub use redemption::{RedemptionData, RedemptionError, RedemptionManager, RedemptionRequest};

// Re-export reqwest for use in dependent crates
pub use reqwest;
