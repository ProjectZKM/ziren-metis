# Metis signature guest

One Ziren proof per Metis Batch. The records a Batch publishes on L1 are
unsigned. This program proves that the signatures those records need exist,
and commits the Batch's 152-byte journal and its schedule commitment for the
[aggregation guest](aggregation.md).

A height needs:

- the winning Bid, signed by the sequencer's key;
- the block, signed by the validator's key;
- one proof of possession per key reveal of its candidate.

| Part | Where |
| --- | --- |
| Input, checks and journal | [`crates/signature`](../../crates/signature/src/lib.rs), on Metis `metis-protocol` `ObligationVerifier` |
| Guest entrypoint | [`src/main.rs`](../../guest/signature/src/main.rs) |
| Execution in the Ziren executor | [`host`](../../host/bin/execute_signature.rs) `execute-signature` |

## What it checks

The input gives the signature obligations of each height, not its record. Per
height, in order:

- They are the obligations of the winning Bid, if there is one, of the block,
  and of the key reveals, in this order.
- They have the journal's network and the next height. The block is the child
  of the previous BlockID, the first one of `parentBlockID`.
- The Bid is signed by the given sequencer key and the block by the given
  validator key. Each key has the KeyID its obligation names, and the
  algorithms are the ones the protocol version allows.
- Every key-reveal sidecar opens the reveal its obligation names, with the
  outcome the obligation claims.

At the end:

- the last BlockID is `lastBlockID`;
- the fold of the obligations (Metis `initial_auth_list_commitment`,
  `append_auth_height`) is `authListCommitment`.

The protocol version is the last one of the schedule in the input.

The program does not know who the validator and the sequencer of a height
are. The range guest derives the same obligations from the roles in the
parent state. Aggregation requires the range guest's fold, the DA proof's and
this journal's to be equal.

## What it leaves to the DA proof

An obligation is a claim about a record. This program does not see the
records, so on its own its proof says only that these keys signed these
digests. The DA proof ties the digests to the Batch.

| A signature proof needs | Checked by |
| --- | --- |
| The obligations are those of the records | DA: it derives them with the same Metis function (`ReplayInputs::auth_roots`) and commits their fold |
| Each record has the Batch's network, version and next height | DA (`ReplayAccumulator::push_inputs`) |
| Its execution time falls under that version in the schedule | DA |
| Its body is the one its header commits to | DA |
| It is the child of the block before, from `parentBlockID` to `lastBlockID` | DA, and this program from the BlockIDs in the obligations |
| Both proofs mean the same obligations | Aggregation: equal `authListCommitment`, heights, BlockIDs, network, version and schedule |

Why an equal fold is enough:

1. The fold hashes, per height, the number of obligations and the hash tree
   root of each. A root covers every field. Unless keccak256 or SHA-256
   collides, equal folds mean equal lists of roots.
2. A root does not say whether it is of a Bid, a block or a key reveal. The
   order does: a list starts with a Bid or the block, a Bid is followed by the
   block, and everything after the block is a key reveal. The first two kinds
   have one type, with their purpose as a field. So a prover cannot present
   one kind as another, for example to have a key of its choice accepted.
3. The length is in the fold, so no obligation can be left out or added.

The tests hold both sides: `signature_batch.rs` in Metis changes
every part of an obligation list, and `segment.rs` changes a record in every
way listed above and expects the DA replay to refuse it.

The DA proof is not alone in this. The range guest replays the same records
and makes the same checks of network, schedule, body and parent
(`ReplayInputs::authenticate_obligations`), derives the obligations from the
roles in the parent state, and aggregation requires its fold to be equal too.

## Pinned configuration

`SIGNATURE_PROOF_VERSION` in `crates/signature` is compiled into the program.
It is Metis's signature proof version 1, and a journal with another version
is rejected. The program key therefore commits to it, and the settlement
proof commits that key as `signatureVkeyCommitment`.

## Input

`write(&SignatureInput)`:

- the protocol schedule;
- the journal to prove;
- per height: the obligations (SSZ `Obligations`), the sequencer's and
  the validator's SSZ `SigningKey`, the two signatures (Bid, then block) and
  the SSZ `KeyRevealSidecar`s in candidate order.

`HeightInput::from_signed_record` builds a height from the signed record a
node archives.

## Output

184 bytes, committed raw: the journal (Metis `SignaturePublicValues`, 152
bytes), then the schedule commitment.

| Journal field | Encoding |
| --- | --- |
| `networkInstanceID` | 32 bytes |
| Protocol version, signature proof version | 4 bytes each, big-endian |
| `startHeight`, `endHeight` | 8 bytes each, big-endian |
| `parentBlockID`, `lastBlockID`, `authListCommitment` | 32 bytes each |

## Build and run

```sh
guest/build.sh signature
cargo run --release -p metis-host --bin execute-signature -- \
    guest/signature/target/mipsel-zkm-zkvm-elf/release/metis-signature-program \
    [archive first last]
```

`execute-signature` runs the ELF in the Ziren executor and checks the
committed bytes against `metis_signature::verify`.

- Without an archive it runs Metis's six-height history under Metis's
  journal for it.
- With a Metis history archive it runs the heights `first..=last` of the
  signed records as one Batch.

The six-height history (1.99M record bytes) costs 138.0M cycles.

Native tests: `cargo test -p metis-signature`. They cover Metis's six-height
history (the journal is Metis's vector), two heights with sixteen key
reveals, and a height with an invalid proof of possession.
