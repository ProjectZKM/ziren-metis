//! Inputs, replay and public values of the Metis range guest.
//!
//! A range proof replays the unsigned records of consecutive heights of one
//! Batch with Metis `StateReplay`, either from Genesis or from an accepted
//! parent, and commits [`RangePublicValues`]. The aggregation guest joins
//! range proofs to each other, to the Batch's DA proof and to the Batch's
//! signature proof.
//!
//! The records carry no signatures. The replay authenticates everything else
//! about a record against the parent state: its height, parent, network and
//! protocol version, the validator and the winning sequencer as the parent
//! state binds them, the auction, the selection and the result. It returns,
//! per height, the roots of the signature obligations this leaves open: the
//! winning Bid by the sequencer's key, the result by the validator's key,
//! and the key-reveal proofs of possession. The replay folds them into a
//! rolling commitment, as it folds the records into the replay accumulator:
//! `authAfter` is `authBefore` extended by Metis
//! `append_auth_height(auth, height, roots)` for every height. `authBefore`
//! is an input and is committed as given. A range proof therefore shows a
//! transition only on the condition that those obligations are signed;
//! aggregation requires the fold of a whole Batch to run from the Batch's
//! initial commitment to the `authListCommitment` the signature program
//! proved signatures for.
//!
//! L1 sources are not authenticated by the replay either: it runs with Metis
//! `Finality::External`, which checks only that a source's fields are those
//! of its execution header and that its finalized Beacon header proves that
//! header's hash. No light client runs. What the replay trusts is therefore
//! exactly:
//!
//! - the parent state, committed as `parent`;
//! - the configuration, committed as [`RollupConfig::hash`];
//! - the protocol schedule, committed as `scheduleCommitment`;
//! - that the obligations folded into `authAfter` are signed;
//! - that the execution block of every L1 source it used is finalized
//!   Ethereum history. The sources are committed as History Facts (see
//!   [`fact`]), and the aggregation guest authenticates each under a
//!   checkpoint registered on L1. A range proof is sound only together with
//!   those checks.
//!
//! The rules of a record are the ones Metis compiles for the protocol
//! version the schedule gives at the record's execution time. The schedule
//! is an input ([`ScheduleWitness`]): the prefix through the version of the
//! proof. The replay rejects a record of another version, and
//! `L1Settlement` supplies the `scheduleCommitment` it holds for the version
//! of the settlement, so a proof under another schedule does not settle.
//!
//! `batch` is settlement context that the replay does not use. It is
//! committed as given; aggregation checks it against the DA proof of the
//! Batch.
use alloy_primitives::{B256, Bytes, U256, keccak256};
use alloy_sol_types::SolValue;
use anyhow::{Context, Result, anyhow, ensure};
use metis_aggregation::{
    Fact, OutboxCheckpoint, RangePublicValues, StateAnchor, history_facts_digest,
};
use metis_execution_stf::replay::{
    BatchScope, Fold, GenesisIdentity, ParentApproval, ParentEvidence, StateParent, open_parent,
};
use metis_protocol::{
    bridge::Checkpoint,
    l1::{Anchor, Authority, Finality},
    normal::Head,
};
pub use metis_schedule::ScheduleWitness;
use serde::{Deserialize, Serialize};
use ssz::Decode;

#[cfg(feature = "archive")]
pub mod archive;

/// Result kind of a height whose candidate was executed and installed.
pub const NORMAL: u8 = 1;

/// Result kind of a height whose candidate was rejected: a CL-only result.
pub const INVALID_PAYLOAD: u8 = 3;

/// Domain tag of [`RollupConfig::hash`], as in `MetisConfig.sol`.
pub const ROLLUP_CONFIG_TAG: &[u8] = b"METIS_ZIREN_CONFIG_V1";

pub use metis_protocol::l1::{
    AuthorityWords, BlobForkWords, L1_AUTHORITY_TAG, authority_hash, authority_words,
};

/// The config serializes as the network file it was parsed from.
mod authority_json {
    use metis_protocol::l1::Authority;
    use serde::{Deserialize, Deserializer, Serializer};

    // The network file travels as its text. A `serde_json::Value` cannot be
    // deserialized by bincode, which the guest reads its input with.
    pub fn serialize<S: Serializer>(a: &Authority, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&a.as_json().to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Authority, D::Error> {
        let text = String::deserialize(d)?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(serde::de::Error::custom)?;
        Authority::from_json(&v).map_err(serde::de::Error::custom)
    }
}

/// The Metis network configuration a replay runs under, apart from the
/// protocol schedule: the network, the execution chain and Genesis height,
/// the Outbox domain and the L1 authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollupConfig {
    /// Metis network instance ID. Committed as `network`.
    pub instance: B256,
    pub chain_id: u64,
    /// Execution height of Genesis.
    pub execution_genesis: u64,
    /// Outbox domain, if the network has an Outbox. Not part of
    /// [`Self::hash`]: `L1Settlement` requires the identity of a present
    /// Outbox checkpoint to be its own `outboxDomain`.
    pub outbox: Option<B256>,
    /// The L1 authority, as parsed from `authority.json`.
    #[serde(with = "authority_json")]
    pub authority: Authority,
}

impl RollupConfig {
    /// The `configHash` the range guest commits and the verifier adapter of
    /// a proof configuration pins:
    ///
    /// `keccak256(abi.encode(keccak256(ROLLUP_CONFIG_TAG), chainId,
    /// executionGenesis, authorityHash))`.
    ///
    /// | Word | Type | Value |
    /// | --- | --- | --- |
    /// | `chainId` | uint64 | Execution chain ID |
    /// | `executionGenesis` | uint64 | Execution height of Genesis |
    /// | `authorityHash` | bytes32 | [`authority_hash`] of the L1 authority |
    ///
    /// Four words, 128 bytes. `configHash` of `MetisConfig.sol` computes the
    /// same.
    pub fn hash(&self) -> B256 {
        keccak256(
            (
                keccak256(ROLLUP_CONFIG_TAG),
                self.chain_id,
                self.execution_genesis,
                authority_hash(&self.authority),
            )
                .abi_encode_params(),
        )
    }
}

/// Where the replay starts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Start {
    /// At Genesis: its SSZ `normal::Head` and the JSON L1 evidence its
    /// source is authenticated with. Checked by
    /// `StateParent::from_witness_genesis_with`.
    Genesis { head: Vec<u8>, evidence: String },
    /// At an accepted parent height, see [`ParentInput`].
    Parent(Box<ParentInput>),
}

/// What Metis `open_parent` reads the parent state from.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParentInput {
    /// SSZ `normal::Header` of the parent height.
    pub header: Vec<u8>,
    /// RLP of the execution header the parent header names by hash: the
    /// parent's own block if the parent is a NORMAL height, else the last
    /// execution block before it. It gives the execution height and state
    /// root, which the result header does not carry.
    pub execution_header: Vec<u8>,
    /// Outbox checkpoint after the parent height.
    pub outbox: Option<OutboxState>,
    /// L1 source the parent CL state publishes.
    pub published: L1Source,
    /// The authentication version the parent CL state holds that source
    /// under.
    pub published_auth_version: B256,
    /// CL frontier opening the `L1_ANCHOR` leaf against the parent consensus root.
    pub source_frontier: Vec<u8>,
    /// Execution trie nodes of the parent's latest L1Origin record.
    pub origin_nodes: Vec<Vec<u8>>,
}

/// `metis_protocol::bridge::Checkpoint`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboxState {
    pub identity: B256,
    pub root: B256,
    pub count: u64,
}

/// `metis_protocol::l1::Anchor`, fees big-endian.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct L1Source {
    pub finalized: B256,
    pub fork_version: [u8; 4],
    pub slot: u64,
    pub execution: B256,
    pub number: u64,
    pub state: B256,
    pub time: u64,
    pub base_fee: U256,
    pub blob_fee: U256,
}

impl From<&Anchor> for L1Source {
    fn from(a: &Anchor) -> Self {
        Self {
            finalized: a.finalized.into(),
            fork_version: a.fork_version,
            slot: a.slot,
            execution: a.execution.into(),
            number: a.number,
            state: a.state.into(),
            time: a.time,
            base_fee: a.base_fee,
            blob_fee: a.blob_fee,
        }
    }
}

impl From<&L1Source> for Anchor {
    fn from(s: &L1Source) -> Self {
        Self {
            finalized: s.finalized.0,
            fork_version: s.fork_version,
            slot: s.slot,
            execution: s.execution.0,
            number: s.number,
            state: s.state.0,
            time: s.time,
            base_fee: s.base_fee,
            blob_fee: s.blob_fee,
        }
    }
}

/// The inputs of one height, as `StateReplay::advance` takes them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HeightInput {
    /// SSZ `ReplayInputs`, the unsigned record: the bytes the DA proof decoded.
    pub record: Vec<u8>,
    /// RLP replay Witness.
    pub witness: Vec<u8>,
    /// Execution header (NORMAL) or candidate header, else empty.
    pub header: Vec<u8>,
    pub requests: Vec<Vec<u8>>,
    /// JSON L1 History authenticating a new source, if the height needs one.
    pub history: Option<String>,
}

/// The range guest's input.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RangeInput {
    pub config: RollupConfig,
    /// The protocol schedule; committed as `scheduleCommitment`.
    pub schedule: ScheduleWitness,
    /// BatchID of the Batch the heights belong to, committed as given.
    pub batch: B256,
    /// Batch replay accumulator before the first height.
    pub accumulator_before: B256,
    /// Commitment to the Batch's signature obligations before the first
    /// height: Metis `initial_auth_list_commitment` for the first range of a
    /// Batch, else the `authAfter` of the range before. Committed as given.
    pub auth_before: B256,
    pub start: Start,
    /// At least one height, consecutive from the start's height + 1.
    pub heights: Vec<HeightInput>,
}

/// One step of the Batch replay accumulator (Metis `ReplayAccumulator::push_replay`)
/// over the SSZ `ReplayInputs` of a height:
/// `keccak256(keccak256("METIS_REPLAY_STEP_V1") ‖ accumulator ‖
/// keccak256(keccak256("METIS_REPLAY_RECORD_V1") ‖ height ‖ len ‖ record))`,
/// height 8 and length 4 bytes big-endian.
pub fn replay_step(accumulator: B256, height: u64, record: &[u8]) -> Result<B256> {
    let len = u32::try_from(record.len())?;
    let mut preimage = Vec::with_capacity(44 + record.len());
    preimage.extend_from_slice(keccak256(b"METIS_REPLAY_RECORD_V1").as_slice());
    preimage.extend_from_slice(&height.to_be_bytes());
    preimage.extend_from_slice(&len.to_be_bytes());
    preimage.extend_from_slice(record);
    let record = keccak256(preimage);
    let mut step = Vec::with_capacity(96);
    step.extend_from_slice(keccak256(b"METIS_REPLAY_STEP_V1").as_slice());
    step.extend_from_slice(accumulator.as_slice());
    step.extend_from_slice(record.as_slice());
    Ok(keccak256(step))
}

/// The part of an L1 evidence the replay reads: the finalized light-client
/// header and the execution header. A bootstrap, committee updates and
/// signatures are for a light client, which the replay does not run.
pub fn bare_evidence(evidence: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "light": {
            "version": evidence["light"]["version"],
            "data": { "finalized_header": evidence["light"]["data"]["finalized_header"] },
        },
        "header": evidence["header"],
    })
}

/// [`bare_evidence`] of a History's evidence. The History's execution and
/// Beacon ancestry are for the light client too.
pub fn bare_history(history: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "Evidence": bare_evidence(&history["Evidence"]) })
}

/// The History [`Fact`] of an L1 source the replay used, whose finality the
/// aggregation guest authenticates.
/// Encoded facts order by slot.
pub fn fact(source: &Anchor) -> Vec<u8> {
    Fact {
        slot: source.slot,
        beacon: source.finalized.into(),
        execution: source.execution.into(),
    }
    .encode()
}

/// The [`StateAnchor`] of a replayed head and its Outbox checkpoint.
pub fn state_anchor(head: &Head, outbox: Option<Checkpoint>) -> StateAnchor {
    let outbox = outbox.map_or(
        OutboxCheckpoint {
            present: false,
            identity: B256::ZERO,
            root: B256::ZERO,
            count: 0,
        },
        |c| OutboxCheckpoint {
            present: true,
            identity: c.identity,
            root: c.root,
            count: c.count,
        },
    );
    StateAnchor {
        consensusHeight: head.h,
        consensusBlockID: head.block_id.into(),
        consensusStateRoot: head.consensus_root.into(),
        executionHeight: head.e,
        executionBlockHash: head.execution_hash.into(),
        executionStateRoot: head.execution_root.into(),
        outbox,
    }
}

/// The replay's output: its public values and the History Facts behind
/// `historyFactsDigest`, which the aggregation input carries.
#[derive(Debug, PartialEq, Eq)]
pub struct RangeOutput {
    pub public_values: RangePublicValues,
    pub facts: Vec<Vec<u8>>,
}

/// Replay `input.heights` and return the public values; any failed check is an error.
pub fn replay(input: &RangeInput) -> Result<RangeOutput> {
    ensure!(!input.heights.is_empty(), "empty range");
    let config = &input.config;
    let authority = config.authority.clone();
    let opened = input.schedule.open()?;
    let schedule = opened.replay(config.instance)?;
    let start = match &input.start {
        Start::Genesis { head, evidence } => {
            let head =
                Head::from_ssz_bytes(head).map_err(|e| anyhow!("Genesis head SSZ: {e:?}"))?;
            ensure!(
                head.e == config.execution_genesis,
                "Genesis head differs from the execution Genesis height"
            );
            let evidence: serde_json::Value =
                serde_json::from_str(evidence).context("Genesis evidence JSON")?;

            // The head is committed as `parent`, which `L1Settlement` holds:
            // its BlockID needs no other source.
            StateParent::from_witness_genesis_with(
                schedule,
                head.block_id.into(),
                head,
                GenesisIdentity {
                    instance: config.instance,
                    chain_id: config.chain_id,
                    protocol_version: schedule.plan().initial_version(),
                },
                config.outbox,
                authority,
                Finality::External,
                &evidence,
            )?
        }
        Start::Parent(resume) => {
            // Metis takes the parent of a resumed replay as approved by its
            // caller. Here nothing is: the openings authenticate it against
            // the two state roots of `parent`, which `L1Settlement` holds.
            let read = open_parent(
                schedule,
                authority,
                ParentEvidence {
                    header: &resume.header,
                    execution_header: &resume.execution_header,
                    published: (&resume.published).into(),
                    published_auth_version: resume.published_auth_version.0,
                    source_frontier: &resume.source_frontier,
                    origin_nodes: resume
                        .origin_nodes
                        .iter()
                        .cloned()
                        .map(Bytes::from)
                        .collect(),
                },
            )?;

            // No BlockID is expected here: the one read is committed in
            // `parent`, with the Outbox checkpoint taken as given, and the
            // aggregation compares both with the accepted anchor or the
            // range before. A range starts from folds the caller commits to
            // and not from the post of a shard, so no applied root is given.
            let block_id = read.head().block_id;
            let (state, opening) = read.approve(ParentApproval {
                block_id,
                chain_id: config.chain_id,
                execution_genesis: config.execution_genesis,
                outbox_domain: config.outbox,
                outbox: resume.outbox.map(|c| Checkpoint {
                    identity: c.identity,
                    root: c.root,
                    count: c.count,
                }),
                applied: None,
            })?;
            StateParent::from_approved(schedule, state, opening)?.with_finality(Finality::External)
        }
    };

    let from = start.parent_state()?;
    let parent = state_anchor(&from.head, from.outbox);
    let first = from.head.h + 1;
    let last = from.head.h + input.heights.len() as u64;

    // The folds are the Batch's only if they chain from its initial ones,
    // which the aggregation checks with the Batch itself. The scope is this
    // range: Metis reads of it the last height and the protocol version.
    let mut range = start.resume_at(
        BatchScope {
            schedule_commitment: opened.commitment,
            version: opened.version,
            start: first,
            end: last,
            parent_id: from.head.block_id.into(),
        },
        Fold {
            replay: input.accumulator_before,
            auth: input.auth_before,
        },
    )?;

    for height in &input.heights {
        let history: Option<serde_json::Value> = height
            .history
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .context("History JSON")?;
        let bytes =
            |items: &[Vec<u8>]| -> Vec<Bytes> { items.iter().cloned().map(Bytes::from).collect() };

        // The accumulator is over the given bytes. It reaches the DA proof's
        // only if they are the canonical bytes the DA proof decoded, so the
        // encoding needs no check here.
        range.advance_encoded(
            &height.record,
            &height.witness,
            &height.header,
            &bytes(&height.requests),
            history.as_ref(),
        )?;
    }

    // The shard: the post-state, both folds, and the L1 sources the replay
    // used. They are the one published at the start, which a range that only
    // inherits still priced DA with, and every one a History authenticated.
    let shard = range.seal_shard()?;
    let post = state_anchor(&shard.post.head, shard.post.outbox);
    let accumulator = shard.cumulative.replay;
    let auth = shard.cumulative.auth;
    let facts: Vec<Vec<u8>> = shard
        .facts
        .iter()
        .map(|f| {
            Fact {
                slot: f.slot,
                beacon: f.beacon_root,
                execution: f.execution_hash,
            }
            .encode()
        })
        .collect();

    Ok(RangeOutput {
        public_values: RangePublicValues {
            network: config.instance,
            scheduleCommitment: opened.commitment,
            protocolVersion: opened.version.0,
            batch: input.batch,
            configHash: config.hash(),
            startHeight: parent.consensusHeight + 1,
            endHeight: post.consensusHeight,
            accumulatorBefore: input.accumulator_before,
            accumulatorAfter: accumulator,
            authBefore: input.auth_before,
            authAfter: auth,
            historyFactsDigest: history_facts_digest(&facts),
            parent,
            post,
        },
        facts,
    })
}

#[cfg(test)]
mod tests {
    /// The guest reads its input with bincode, which cannot deserialize a
    /// `serde_json::Value`: the config must survive a bincode round trip.
    #[test]
    fn rollup_config_survives_bincode() {
        let config = RollupConfig {
            instance: B256::repeat_byte(0x11),
            chain_id: 754157,
            execution_genesis: 0,
            outbox: None,
            authority: vector_authority(),
        };
        let bytes = bincode::serialize(&config).unwrap();
        let back: RollupConfig = bincode::deserialize(&bytes).unwrap();
        assert_eq!(back, config);
        assert_eq!(back.hash(), config.hash());
    }

    use super::*;
    use alloy_primitives::b256;
    use serde_json::Value;

    const VECTOR_AUTHORITY: &str = r#"{
        "preset": "minimal",
        "chain": {
            "chainId": 754157,
            "homesteadBlock": 0,
            "eip150Block": 0,
            "eip155Block": 0,
            "eip158Block": 0,
            "byzantiumBlock": 0,
            "constantinopleBlock": 0,
            "petersburgBlock": 0,
            "istanbulBlock": 0,
            "muirGlacierBlock": 0,
            "berlinBlock": 0,
            "londonBlock": 0,
            "arrowGlacierBlock": 0,
            "grayGlacierBlock": 0,
            "mergeNetsplitBlock": 0,
            "shanghaiTime": 0,
            "cancunTime": 0,
            "pragueTime": 0,
            "osakaTime": 0,
            "amsterdamTime": 0,
            "blobSchedule": {
                "cancun": {"target": 3, "max": 6, "baseFeeUpdateFraction": 3338477},
                "prague": {"target": 6, "max": 9, "baseFeeUpdateFraction": 5007716},
                "bpo3": {"target": 9, "max": 12, "baseFeeUpdateFraction": 111}
            }
        },
        "genesis": "0x5555555555555555555555555555555555555555555555555555555555555555",
        "beaconGenesis": {"genesis_time": "1795873690", "genesis_validators_root": "0x6666666666666666666666666666666666666666666666666666666666666666"},
        "slotSeconds": 3,
        "lightClient": {"Checkpoint": "0x7777777777777777777777777777777777777777777777777777777777777777", "ForkVersion": "0x070b81ed"}
    }"#;

    /// `a` with one field of its network file changed, parsed again.
    /// The Hoodi testnet authority, pinned with the Prover's `l1AuthorityHash`.
    const HOODI_AUTHORITY: &str = r#"{"preset":"mainnet","Chain":{"chainId":560048,"homesteadBlock":0,"daoForkSupport":true,"eip150Block":0,"eip155Block":0,"eip158Block":0,"eip170Block":0,"byzantiumBlock":0,"constantinopleBlock":0,"petersburgBlock":0,"istanbulBlock":0,"muirGlacierBlock":0,"berlinBlock":0,"londonBlock":0,"mergeNetsplitBlock":0,"shanghaiTime":0,"cancunTime":0,"pragueTime":1742999832,"osakaTime":1761677592,"bpo1Time":1762365720,"bpo2Time":1762955544,"amsterdamTime":1797361944,"terminalTotalDifficulty":0,"depositContractAddress":"0x00000000219ab540356cbb839cbe05303d7705fa","ethash":{},"blobSchedule":{"cancun":{"target":3,"max":6,"baseFeeUpdateFraction":3338477},"prague":{"target":6,"max":9,"baseFeeUpdateFraction":5007716},"bpo1":{"target":10,"max":15,"baseFeeUpdateFraction":8346193},"bpo2":{"target":14,"max":21,"baseFeeUpdateFraction":11684671}}},"Genesis":"0xbbe312868b376a3001692a646dd2d7d1e4406380dfd86b98aa8a34d1557c971b","BeaconGenesis":{"genesis_time":"1742213400","genesis_validators_root":"0x212f13fc4df078b6cb7db228f1c8307566dcecf900867401a92023d7ba99cb5f"},"SlotSeconds":12,"LightClient":{"Checkpoint":"0xdf21318f72c0e887d46a29c0d24d7bc13f469058892f7b3a428407f2c897e003","ForkVersion":"0x80000910"}}"#;

    #[test]
    fn hoodi_authority_hash_pin() {
        let hoodi = Authority::from_json(&serde_json::from_str(HOODI_AUTHORITY).unwrap()).unwrap();
        assert_eq!(
            authority_hash(&hoodi),
            b256!("b046372048a155c509bb8658861cb15bf0b32d88728cb2c63950e0b813248505")
        );
    }

    fn edited(a: &Authority, change: impl FnOnce(&mut Value)) -> Authority {
        let mut v = a.as_json().clone();
        change(&mut v);
        Authority::from_json(&v).unwrap()
    }

    fn vector_authority() -> Authority {
        Authority::from_json(&serde_json::from_str(VECTOR_AUTHORITY).unwrap()).unwrap()
    }

    /// The hashes are of `cast abi-encode` of the same words, computed
    /// independently of this crate, and are also pinned for
    /// `l1AuthorityHash` of `MetisConfig.sol` (`testL1AuthorityHashVectors`).
    #[test]
    fn authority_hash_vectors() {
        let authority = vector_authority();
        let full = b256!("c6436835dc1d8fa7658f45a41696d33afc5777c832491d6455973bf6c863f871");
        assert_eq!(authority_hash(&authority), full);

        // The same authority written another way: other key order and
        // spacing, mixed-case hex, and fields the replay does not read.
        let rewritten = Authority::from_json(&serde_json::from_str(
            r#"{"lightClient":{"ForkVersion":"0x070B81ED","Checkpoint":"0x7777777777777777777777777777777777777777777777777777777777777777"},
            "slotSeconds":3,
            "beaconGenesis":{"genesis_validators_root":"0x6666666666666666666666666666666666666666666666666666666666666666","genesis_time":"1795873690"},
            "genesis":"0x5555555555555555555555555555555555555555555555555555555555555555",
            "chain":{"homesteadBlock":0,"eip150Block":0,"eip155Block":0,"eip158Block":0,"byzantiumBlock":0,"constantinopleBlock":0,"petersburgBlock":0,"istanbulBlock":0,"muirGlacierBlock":0,"berlinBlock":0,"arrowGlacierBlock":0,"grayGlacierBlock":0,"mergeNetsplitBlock":0,"shanghaiTime":0,"blobSchedule":{"bpo3":{"baseFeeUpdateFraction":111,"max":12,"target":9},
            "prague":{"max":9,"baseFeeUpdateFraction":5007716,"target":6},"cancun":{"target":3,"max":6,"baseFeeUpdateFraction":3338477}},
            "amsterdamTime":0,"osakaTime":0,"pragueTime":0,"cancunTime":0,"londonBlock":0,
            "chainId":754157},"preset":"minimal"}"#,
        ).unwrap())
        .unwrap();
        assert_eq!(authority_hash(&rewritten), full);

        // An absent value is a zero word with its flag false.
        // A field the replay reads is bound, also in the last fork.
        let other = edited(&authority, |v| v["slotSeconds"] = 2.into());
        assert_ne!(authority_hash(&other), full);
        let other = edited(&authority, |v| {
            v["chain"]["bpo5Time"] = 0.into();
            v["chain"]["blobSchedule"]["bpo5"] =
                serde_json::json!({"target": 1, "max": 2, "baseFeeUpdateFraction": 3});
        });
        assert_ne!(authority_hash(&other), full);
    }

    /// Every field of the configuration hash is bound, the authority by its
    /// hash. The network and the Outbox domain are not part of it.
    #[test]
    fn config_hash_binds_its_words() {
        let config = RollupConfig {
            instance: B256::repeat_byte(0x11),
            chain_id: 1088,
            execution_genesis: 7,
            outbox: Some(B256::repeat_byte(0x33)),
            authority: vector_authority(),
        };
        let words = (
            keccak256(ROLLUP_CONFIG_TAG),
            1088u64,
            7u64,
            authority_hash(&config.authority),
        );
        assert_eq!(config.hash(), keccak256(words.abi_encode_params()));

        let mut other = config.clone();
        other.authority = edited(&config.authority, |v| v["slotSeconds"] = 2.into());
        assert_ne!(other.hash(), config.hash());
        let mut other = config.clone();
        other.execution_genesis += 1;
        assert_ne!(other.hash(), config.hash());
        let mut other = config.clone();
        other.chain_id += 1;
        assert_ne!(other.hash(), config.hash());

        let mut same = config.clone();
        same.instance = B256::repeat_byte(0x12);
        same.outbox = None;
        assert_eq!(same.hash(), config.hash());
    }
}
