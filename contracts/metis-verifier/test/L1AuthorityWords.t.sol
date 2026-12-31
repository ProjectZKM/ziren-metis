// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Test, console2} from "forge-std/Test.sol";
import {HoodiFile} from "./HoodiFile.sol";
import {L1Authority, L1BlobFork, l1AuthorityWords, l1AuthorityHash} from "../src/MetisConfig.sol";

/// @dev Checks the words and the hash of each vector authority against the vector the Metis Rust tests read,
///      `spec/testvectors/l1-authority/authority-words.json`, of which prover/tests/data holds a copy. Each test
///      also logs what it computed, which is where the file's words and hash come from.
contract L1AuthorityWordsExport is HoodiFile {
    string private constant VECTORS_PATH = "../../prover/tests/data/authority-words.json";

    /// @dev Logs the words and the hash of `a`, then asserts them against vector `index`, named `name`.
    function checkVector(L1Authority memory a, string memory index, string memory name) private view {
        console2.logBytes(l1AuthorityWords(a));
        console2.logBytes32(l1AuthorityHash(a));

        string memory json = vm.readFile(VECTORS_PATH);
        string memory vector = string.concat(".vectors[", index, "]");
        assertEq(vm.parseJsonString(json, string.concat(vector, ".name")), name);
        bytes32[] memory words = vm.parseJsonBytes32Array(json, string.concat(vector, ".words"));
        assertEq(l1AuthorityWords(a), abi.encodePacked(words));
        assertEq(l1AuthorityHash(a), vm.parseJsonBytes32(json, string.concat(vector, ".hash")));
    }

    function vectorAuthority() private pure returns (L1Authority memory a) {
        a.preset = 1;
        a.chainId = 754157;
        a.executionGenesis = bytes32(uint256(0x5555555555555555555555555555555555555555555555555555555555555555));
        a.genesisTime = 1795873690;
        a.genesisValidatorsRoot = bytes32(uint256(0x6666666666666666666666666666666666666666666666666666666666666666));
        a.slotSeconds = 3;
        a.checkpoint = bytes32(uint256(0x7777777777777777777777777777777777777777777777777777777777777777));
        a.forkVersion = 0x070b81ed;
        a.hasOsaka = true;
        (a.hasAmsterdam, a.amsterdamTime) = (true, 0);
        a.blobForks[0] = L1BlobFork(true, 0, true, 6, 3338477);
        a.blobForks[1] = L1BlobFork(true, 0, true, 9, 5007716);
        a.blobForks[4] = L1BlobFork(false, 0, true, 12, 111);
    }

    function testExportL1AuthorityWords() public view {
        checkVector(vectorAuthority(), "0", "vector");
    }

    /// @dev The Hoodi testnet authority, from `spec/testvectors/l1-authority/hoodi.json`.
    function hoodiAuthority() private pure returns (L1Authority memory a) {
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

    function testExportHoodiWords() public view {
        L1Authority memory a = hoodiFromFile();
        // The file parses to the hand-written Hoodi authority.
        assertEq(l1AuthorityWords(a), l1AuthorityWords(hoodiAuthority()));
        checkVector(a, "1", "hoodi");
    }
}
