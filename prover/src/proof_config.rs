//! The proof configuration as the document the deployment script of
//! `MetisZirenVerifier` reads (`contracts/metis-verifier`): the program keys
//! and configuration hash the verifier pins, and the configuration that hash
//! is of, field by field as `MetisConfig` and `L1Authority` of
//! `MetisConfig.sol`.
//!
//! Integers are decimal strings, since an epoch can be `u64::MAX`. An absent
//! value is zero with its flag false, as it is hashed.
//!
//! Also the hashes Metis `L1Settlement` knows the configuration by, as
//! `MetisConfig.sol` computes them.
use crate::contracts::Programs;
use alloy_primitives::{B256, hex, keccak256};
use alloy_sol_types::SolValue;
use metis_protocol::l1::Authority;
use metis_range::{RollupConfig, authority_words};
use serde_json::{Value, json};

/// `L1Authority`, from the words the authority hash is over.
fn authority(a: &Authority) -> Value {
    let w = authority_words(a);
    let forks: Vec<Value> = w
        .blobForks
        .iter()
        .map(|f| {
            json!({
                "hasTime": f.hasTime,
                "time": f.time.to_string(),
                "hasSchedule": f.hasSchedule,
                "max": f.max.to_string(),
                "baseFeeUpdateFraction": f.baseFeeUpdateFraction.to_string(),
            })
        })
        .collect();
    json!({
        "preset": w.preset.to_string(),
        "chainId": w.chainId.to_string(),
        "executionGenesis": hex::encode_prefixed(w.executionGenesis),
        "genesisTime": w.genesisTime.to_string(),
        "genesisValidatorsRoot": hex::encode_prefixed(w.genesisValidatorsRoot),
        "slotSeconds": w.slotSeconds.to_string(),
        "checkpoint": hex::encode_prefixed(w.checkpoint),
        "forkVersion": hex::encode_prefixed(w.forkVersion),
        "hasOsaka": w.hasOsaka,
        "osakaTime": w.osakaTime.to_string(),
        "hasAmsterdam": w.hasAmsterdam,
        "amsterdamTime": w.amsterdamTime.to_string(),
        "blobForks": forks,
    })
}

/// The document of the configuration requests are made under.
pub fn document(p: &Programs, r: &RollupConfig) -> Value {
    json!({
        "programs": {
            "aggregationVkey": p.aggregation_vkey,
            "rangeVkeyCommitment": p.range_vkey,
            "daVkeyCommitment": p.da_vkey,
            "signatureVkeyCommitment": p.signature_vkey,
            "configHash": p.config_hash,
        },
        "config": {
            "chainId": r.chain_id.to_string(),
            "executionGenesis": r.execution_genesis.to_string(),
            "authority": authority(&r.authority),
        },
    })
}

/// DA codec version of `L1Settlement`, which the DA program decodes.
pub const DA_CODEC_VERSION: u32 = 1;

/// `childProgramsCommitment` of `MetisConfig.sol`: the four words the
/// aggregation guest commits after the settlement's public values.
pub fn child_programs_commitment(p: &Programs) -> B256 {
    keccak256(
        (
            keccak256("METIS_ZIREN_CHILD_PROGRAMS_V1"),
            p.range_vkey,
            p.da_vkey,
            p.signature_vkey,
            p.config_hash,
        )
            .abi_encode_params(),
    )
}

/// Metis's `settlementProgramCommitment` of the programs verified by the
/// Ziren verifier of `verifier_hash` (its `VERIFIER_HASH`): the `program`
/// the settlement's owner approves the configuration with.
pub fn program_commitment(p: &Programs, verifier_hash: B256) -> B256 {
    keccak256(
        (
            keccak256("METIS_SETTLEMENT_PROGRAM_V1"),
            p.aggregation_vkey,
            child_programs_commitment(p),
            verifier_hash,
            keccak256("METIS_ZIREN_JOURNAL_V1"),
        )
            .abi_encode_params(),
    )
}

/// Metis's `productionProofConfigHash`: the key of
/// `L1Settlement.proofConfigs`, and `PROOF_CONFIG_HASH` of the service.
pub fn proof_config_hash(protocol_version: u32, history_version: u32, program: B256) -> B256 {
    keccak256(
        (
            keccak256("METIS_SETTLEMENT_PROFILE_CONFIG_V1"),
            protocol_version,
            DA_CODEC_VERSION,
            keccak256("METIS_DA_BLOB_KZG_V1"),
            keccak256("METIS_BLOB_ROOT_V1"),
            history_version,
            program,
            keccak256("METIS_SETTLEMENT_PUBLIC_VALUES_V2"),
        )
            .abi_encode_params(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::rollup_config;
    use alloy_primitives::b256;

    const MANIFEST: &str = r#"{
        "Instance": "0x1111111111111111111111111111111111111111111111111111111111111111",
        "ChainID": 1088
    }"#;

    const AUTHORITY: &str = r#"{"preset":"mainnet","Chain":{"chainId":560048,"homesteadBlock":0,"daoForkSupport":true,"eip150Block":0,"eip155Block":0,"eip158Block":0,"eip170Block":0,"byzantiumBlock":0,"constantinopleBlock":0,"petersburgBlock":0,"istanbulBlock":0,"muirGlacierBlock":0,"berlinBlock":0,"londonBlock":0,"mergeNetsplitBlock":0,"shanghaiTime":0,"cancunTime":0,"pragueTime":1742999832,"osakaTime":1761677592,"bpo1Time":1762365720,"bpo2Time":1762955544,"amsterdamTime":1797361944,"terminalTotalDifficulty":0,"depositContractAddress":"0x00000000219ab540356cbb839cbe05303d7705fa","ethash":{},"blobSchedule":{"cancun":{"target":3,"max":6,"baseFeeUpdateFraction":3338477},"prague":{"target":6,"max":9,"baseFeeUpdateFraction":5007716},"bpo1":{"target":10,"max":15,"baseFeeUpdateFraction":8346193},"bpo2":{"target":14,"max":21,"baseFeeUpdateFraction":11684671}}},"Genesis":"0xbbe312868b376a3001692a646dd2d7d1e4406380dfd86b98aa8a34d1557c971b","BeaconGenesis":{"genesis_time":"1742213400","genesis_validators_root":"0x212f13fc4df078b6cb7db228f1c8307566dcecf900867401a92023d7ba99cb5f"},"SlotSeconds":12,"LightClient":{"Checkpoint":"0xdf21318f72c0e887d46a29c0d24d7bc13f469058892f7b3a428407f2c897e003","ForkVersion":"0x80000910"}}"#;

    const CONFIG_HASH: B256 =
        b256!("71b7de23b7d62c87f8588c5262fcb1938e010d8c5e351d9b1a68f43e78570e08");

    fn programs() -> Programs {
        Programs {
            aggregation_vkey: B256::repeat_byte(0xa1),
            range_vkey: B256::repeat_byte(0xa2),
            da_vkey: B256::repeat_byte(0xa3),
            signature_vkey: B256::repeat_byte(0xa4),
            config_hash: CONFIG_HASH,
        }
    }

    /// The document of the configuration whose hash `MetisConfig.sol` and
    /// the range program pin, as the deployment script's test reads it. The
    /// Outbox domain is not part of it.
    #[test]
    fn document_of_the_vector_configuration() {
        let rollup = rollup_config(MANIFEST, AUTHORITY, 7, Some(B256::repeat_byte(0x33))).unwrap();
        assert_eq!(rollup.hash(), CONFIG_HASH);
        let expected: Value =
            serde_json::from_str(include_str!("../tests/data/proof-config.json")).unwrap();
        assert_eq!(document(&programs(), &rollup), expected);
    }

    /// The hashes of `testProofConfigHashVectors` of `MetisZirenVerifier`,
    /// computed with `cast` from the words.
    #[test]
    fn proof_config_hash_vectors() {
        let p = programs();
        assert_eq!(
            child_programs_commitment(&p),
            b256!("2e063e99b94e47800725dd62ed2a28b7366fc9ae21de753cc23f48a9d9a2ef4e")
        );
        let program = program_commitment(&p, B256::repeat_byte(0xa5));
        assert_eq!(
            program,
            b256!("a7238839d4ba17a7b22d245e3fb13aeab7eeb20d305a26bbf7e1b629dadaa41c")
        );
        assert_eq!(
            proof_config_hash(3, 2, program),
            b256!("4b834e824bae3497b87264a8776ccc72946570add638c718da5a18f958458b35")
        );
    }
}
