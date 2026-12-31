// SPDX-License-Identifier: MIT
pragma solidity ^0.8.20;

import {Test} from "forge-std/Test.sol";
import {L1Authority, L1BlobFork} from "../src/MetisConfig.sol";

/// @dev Reads the Hoodi testnet authority from the file the Metis Rust tests use.
abstract contract HoodiFile is Test {
    string internal constant HOODI_PATH = "../../prover/tests/data/hoodi.json";

    function hoodiFromFile() internal view returns (L1Authority memory a) {
        string memory json = vm.readFile(HOODI_PATH);
        a.preset = keccak256(bytes(vm.parseJsonString(json, ".preset"))) == keccak256("minimal") ? 1 : 0;
        a.chainId = uint64(vm.parseJsonUint(json, ".Chain.chainId"));
        a.executionGenesis = vm.parseJsonBytes32(json, ".Genesis");
        a.genesisTime = uint64(vm.parseUint(vm.parseJsonString(json, ".BeaconGenesis.genesis_time")));
        a.genesisValidatorsRoot = vm.parseJsonBytes32(json, ".BeaconGenesis.genesis_validators_root");
        a.slotSeconds = uint64(vm.parseJsonUint(json, ".SlotSeconds"));
        a.checkpoint = vm.parseJsonBytes32(json, ".LightClient.Checkpoint");
        a.forkVersion = bytes4(uint32(vm.parseUint(vm.parseJsonString(json, ".LightClient.ForkVersion"))));
        a.hasOsaka = vm.keyExistsJson(json, ".Chain.osakaTime");
        a.osakaTime = a.hasOsaka ? uint64(vm.parseJsonUint(json, ".Chain.osakaTime")) : 0;
        a.hasAmsterdam = vm.keyExistsJson(json, ".Chain.amsterdamTime");
        a.amsterdamTime = a.hasAmsterdam ? uint64(vm.parseJsonUint(json, ".Chain.amsterdamTime")) : 0;
        string[7] memory names = ["cancun", "prague", "bpo1", "bpo2", "bpo3", "bpo4", "bpo5"];
        for (uint256 i; i < names.length; ++i) {
            a.blobForks[i] = blobFork(json, names[i]);
        }
    }

    /// @dev The activation time and the blob schedule of a blob fork; absent ones are zero words.
    function blobFork(string memory json, string memory name) private view returns (L1BlobFork memory f) {
        string memory time = string.concat(".Chain.", name, "Time");
        f.hasTime = vm.keyExistsJson(json, time);
        f.time = f.hasTime ? uint64(vm.parseJsonUint(json, time)) : 0;
        string memory schedule = string.concat(".Chain.blobSchedule.", name);
        f.hasSchedule = vm.keyExistsJson(json, schedule);
        if (f.hasSchedule) {
            f.max = uint64(vm.parseJsonUint(json, string.concat(schedule, ".max")));
            f.baseFeeUpdateFraction = uint64(vm.parseJsonUint(json, string.concat(schedule, ".baseFeeUpdateFraction")));
        }
    }
}
