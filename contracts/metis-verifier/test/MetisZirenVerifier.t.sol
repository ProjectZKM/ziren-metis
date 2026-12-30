// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Test} from "forge-std/Test.sol";
import {IZKMVerifierWithHash} from "@zkm-contracts/IZKMVerifier.sol";
import {MetisZirenVerifier} from "../src/MetisZirenVerifier.sol";
import {Deploy} from "../script/Deploy.s.sol";
import {
    Programs,
    MetisConfig,
    L1Authority,
    L1BlobFork,
    l1AuthorityHash,
    configHash,
    childProgramsCommitment,
    settlementProgram,
    settlementProgramCommitment,
    productionProofConfigHash
} from "../src/MetisConfig.sol";

/// @dev Accepts one key, public values and proof, and reverts for anything else, as a Ziren verifier does.
contract OneProofVerifier {
    bytes32 public immutable VERIFIER_HASH;
    bytes32 private immutable accepted;

    constructor(bytes32 hash, bytes32 vkey, bytes memory publicValues, bytes memory proof) {
        VERIFIER_HASH = hash;
        accepted = keccak256(abi.encode(vkey, publicValues, proof));
    }

    function verifyProof(bytes32 vkey, bytes calldata publicValues, bytes calldata proof) external view {
        require(keccak256(abi.encode(vkey, publicValues, proof)) == accepted, "invalid proof");
    }
}

contract MetisZirenVerifierTest is Test {
    bytes32 constant AGGREGATION = bytes32(uint256(0xa1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1));
    bytes32 constant RANGE = bytes32(uint256(0xa2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2));
    bytes32 constant DA = bytes32(uint256(0xa3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3a3));
    bytes32 constant SIGNATURE = bytes32(uint256(0xa4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4a4));
    bytes32 constant VERIFIER_HASH =
        bytes32(uint256(0xa5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5));

    // Computed with `cast` from the words, independently of the contracts, and pinned in the prover too.
    bytes32 constant CONFIG_HASH = 0x71b7de23b7d62c87f8588c5262fcb1938e010d8c5e351d9b1a68f43e78570e08;
    bytes32 constant CHILD_PROGRAMS = 0x2e063e99b94e47800725dd62ed2a28b7366fc9ae21de753cc23f48a9d9a2ef4e;
    bytes32 constant PROGRAM = 0xa7238839d4ba17a7b22d245e3fb13aeab7eeb20d305a26bbf7e1b629dadaa41c;
    bytes32 constant PROOF_CONFIG_HASH = 0x4b834e824bae3497b87264a8776ccc72946570add638c718da5a18f958458b35;

    uint32 constant PROTOCOL_VERSION = 3;
    uint32 constant HISTORY_VERSION = 2;
    bytes constant PROOF = hex"a5a5a5a501020304";

    function hashed(OneProofVerifier v) private pure returns (IZKMVerifierWithHash) {
        return IZKMVerifierWithHash(address(v));
    }

    function vectorAuthority() private pure returns (L1Authority memory a) {
        a.preset = 0;
        a.chainId = 560048;
        a.executionGenesis = bytes32(0xbbe312868b376a3001692a646dd2d7d1e4406380dfd86b98aa8a34d1557c971b);
        a.genesisTime = 1742213400;
        a.genesisValidatorsRoot = bytes32(0x212f13fc4df078b6cb7db228f1c8307566dcecf900867401a92023d7ba99cb5f);
        a.slotSeconds = 12;
        a.checkpoint = bytes32(0xdf21318f72c0e887d46a29c0d24d7bc13f469058892f7b3a428407f2c897e003);
        a.forkVersion = 0x80000910;
        a.hasOsaka = true;
        a.osakaTime = 1761677592;
        a.hasAmsterdam = true;
        a.amsterdamTime = 1797361944;
        a.blobForks[0] = L1BlobFork(true, 0, true, 6, 3338477);
        a.blobForks[1] = L1BlobFork(true, 1742999832, true, 9, 5007716);
        a.blobForks[2] = L1BlobFork(true, 1762365720, true, 15, 8346193);
        a.blobForks[3] = L1BlobFork(true, 1762955544, true, 21, 11684671);
    }

    function vectorPrograms() private pure returns (Programs memory) {
        return Programs(AGGREGATION, RANGE, DA, SIGNATURE, CONFIG_HASH);
    }

    /// @dev Public values of the vector configuration: 28 words, the third its hash.
    function publicValues() private pure returns (bytes memory values) {
        bytes32[28] memory words;

        for (uint256 i; i < 28; ++i) {
            words[i] = keccak256(abi.encode("word", i));
        }

        words[2] = PROOF_CONFIG_HASH;
        values = abi.encodePacked(words);
    }

    function committed(bytes memory values) private pure returns (bytes memory) {
        return bytes.concat(values, abi.encode(RANGE, DA, SIGNATURE, CONFIG_HASH));
    }

    function deploy(bytes memory values) private returns (MetisZirenVerifier) {
        OneProofVerifier ziren = new OneProofVerifier(VERIFIER_HASH, AGGREGATION, committed(values), PROOF);
        return new MetisZirenVerifier(hashed(ziren), vectorPrograms(), PROTOCOL_VERSION, HISTORY_VERSION);
    }

    function testL1AuthorityHashVectors() public pure {
        L1Authority memory a = vectorAuthority();
        bytes32 full = 0xb046372048a155c509bb8658861cb15bf0b32d88728cb2c63950e0b813248505;
        assertEq(l1AuthorityHash(a), full);

        // An absent time or schedule hashes as zero, whatever the fields hold.
        (a.blobForks[4].max, a.blobForks[4].baseFeeUpdateFraction) = (3, 4);
        a.blobForks[5] = L1BlobFork(false, 9, false, 9, 9);
        a.blobForks[4].time = 5;
        assertEq(l1AuthorityHash(a), full);

        // A present value is bound, also in the last fork.
        a = vectorAuthority();
        a.checkpoint = bytes32(uint256(1));
        assertNotEq(l1AuthorityHash(a), full);
        a = vectorAuthority();
        a.blobForks[6] = L1BlobFork(true, 0, false, 0, 0);
        assertNotEq(l1AuthorityHash(a), full);
    }

    function testConfigHashVectors() public pure {
        MetisConfig memory c = MetisConfig(1088, 7, vectorAuthority());
        assertEq(configHash(c), CONFIG_HASH);

        // Every word is bound, the authority by its hash.
        c.chainId = 1089;
        assertNotEq(configHash(c), CONFIG_HASH);
        c = MetisConfig(1088, 8, vectorAuthority());
        assertNotEq(configHash(c), CONFIG_HASH);
        c = MetisConfig(1088, 7, vectorAuthority());
        c.authority.slotSeconds = 2;
        assertNotEq(configHash(c), CONFIG_HASH);
    }

    function testProofConfigHashVectors() public pure {
        Programs memory p = vectorPrograms();
        assertEq(childProgramsCommitment(p), CHILD_PROGRAMS);
        bytes32 program = settlementProgramCommitment(settlementProgram(p, VERIFIER_HASH));
        assertEq(program, PROGRAM);
        assertEq(productionProofConfigHash(PROTOCOL_VERSION, HISTORY_VERSION, program), PROOF_CONFIG_HASH);

        // Another program, verifier or version is another configuration.
        p.signatureVkeyCommitment = bytes32(uint256(1));
        assertNotEq(childProgramsCommitment(p), CHILD_PROGRAMS);
        assertNotEq(settlementProgramCommitment(settlementProgram(vectorPrograms(), bytes32(uint256(1)))), PROGRAM);
        assertNotEq(productionProofConfigHash(PROTOCOL_VERSION + 1, HISTORY_VERSION, program), PROOF_CONFIG_HASH);
        assertNotEq(productionProofConfigHash(PROTOCOL_VERSION, HISTORY_VERSION + 1, program), PROOF_CONFIG_HASH);
    }

    function testTellsItsConfiguration() public {
        MetisZirenVerifier adapter = deploy(publicValues());
        assertEq(adapter.verifierHash(), VERIFIER_HASH);
        assertEq(adapter.aggregationVkey(), AGGREGATION);
        assertEq(adapter.rangeVkeyCommitment(), RANGE);
        assertEq(adapter.daVkeyCommitment(), DA);
        assertEq(adapter.signatureVkeyCommitment(), SIGNATURE);
        assertEq(adapter.configHash(), CONFIG_HASH);
        assertEq(adapter.protocolVersion(), PROTOCOL_VERSION);
        assertEq(adapter.historyVersion(), HISTORY_VERSION);
        assertEq(adapter.programCommitment(), PROGRAM);
        assertEq(adapter.proofConfigHash(), PROOF_CONFIG_HASH);
    }

    /// @dev The call `L1Settlement` makes (`verifyProof` of `IProofVerifier.sol`): a static call whose answer
    ///      counts only as one word of value one.
    function accepted(MetisZirenVerifier adapter, bytes memory values, bytes memory proof) private view returns (bool) {
        (bool success, bytes memory result) =
            address(adapter).staticcall(abi.encodeCall(MetisZirenVerifier.verify, (values, proof)));
        return success && result.length == 32 && abi.decode(result, (uint256)) == 1;
    }

    function testVerifiesOverTheValuesAndItsFourWords() public {
        bytes memory values = publicValues();
        MetisZirenVerifier adapter = deploy(values);
        assertTrue(accepted(adapter, values, PROOF));

        // Another proof, or other values of the same configuration.
        assertFalse(accepted(adapter, values, hex"a5a5a5a5"));
        bytes memory other = publicValues();
        other[27 * 32] ^= 0x01;
        assertFalse(accepted(adapter, other, PROOF));
    }

    function testRefusesValuesOfAnotherConfiguration() public {
        // The Ziren verifier accepts these values, which name another configuration: refused before it is asked.
        bytes memory values = publicValues();
        values[2 * 32] ^= 0x01;
        MetisZirenVerifier adapter = deploy(values);
        assertFalse(adapter.verify(values, PROOF));

        // Values of another length: with the four words already appended, or cut short.
        bytes memory good = publicValues();
        adapter = deploy(good);
        assertFalse(adapter.verify(committed(good), PROOF));
        assertFalse(adapter.verify(new bytes(27 * 32), PROOF));
        assertFalse(adapter.verify("", PROOF));
    }

    function testAProofOfOtherProgramsFails() public {
        // A proof of the same values with another range program commits other words after them.
        bytes memory values = publicValues();
        bytes memory foreign = bytes.concat(values, abi.encode(bytes32(uint256(9)), DA, SIGNATURE, CONFIG_HASH));
        OneProofVerifier ziren = new OneProofVerifier(VERIFIER_HASH, AGGREGATION, foreign, PROOF);
        MetisZirenVerifier adapter =
            new MetisZirenVerifier(hashed(ziren), vectorPrograms(), PROTOCOL_VERSION, HISTORY_VERSION);
        assertFalse(accepted(adapter, values, PROOF));
    }

    function testRejectsAnIncompleteConfiguration() public {
        OneProofVerifier ziren = new OneProofVerifier(VERIFIER_HASH, AGGREGATION, "", "");
        Programs memory p = vectorPrograms();

        vm.expectRevert(MetisZirenVerifier.InvalidConfiguration.selector);
        new MetisZirenVerifier(IZKMVerifierWithHash(address(0xdead)), p, PROTOCOL_VERSION, HISTORY_VERSION);
        vm.expectRevert(MetisZirenVerifier.InvalidConfiguration.selector);
        new MetisZirenVerifier(hashed(ziren), p, 0, HISTORY_VERSION);
        vm.expectRevert(MetisZirenVerifier.InvalidConfiguration.selector);
        new MetisZirenVerifier(hashed(ziren), p, PROTOCOL_VERSION, 0);

        OneProofVerifier unnamed = new OneProofVerifier(0, AGGREGATION, "", "");
        vm.expectRevert(MetisZirenVerifier.InvalidConfiguration.selector);
        new MetisZirenVerifier(hashed(unnamed), p, PROTOCOL_VERSION, HISTORY_VERSION);

        p.configHash = 0;
        vm.expectRevert(MetisZirenVerifier.InvalidConfiguration.selector);
        new MetisZirenVerifier(hashed(ziren), p, PROTOCOL_VERSION, HISTORY_VERSION);
        p = vectorPrograms();
        p.daVkeyCommitment = 0;
        vm.expectRevert(MetisZirenVerifier.InvalidConfiguration.selector);
        new MetisZirenVerifier(hashed(ziren), p, PROTOCOL_VERSION, HISTORY_VERSION);
    }

    /// @dev The document the prover's `proof_config` test pins for the vector configuration.
    function testDeploymentReadsTheProversDocument() public {
        string memory json = vm.readFile("../../prover/tests/data/proof-config.json");
        Deploy script = new Deploy();
        Programs memory p = script.programs(json);
        assertEq(keccak256(abi.encode(p)), keccak256(abi.encode(vectorPrograms())));

        // A configuration hash that is not of the listed configuration.
        string memory wrong = vm.replace(json, "\"executionGenesis\": \"7\"", "\"executionGenesis\": \"8\"");
        assertNotEq(keccak256(bytes(wrong)), keccak256(bytes(json)));
        vm.expectRevert("configuration hash");
        script.programs(wrong);
    }
}
