# Test vectors

Reference inputs and expected output for testing LiTS encoders. Each file contains the configuration of a time series, the input samples and the blocks and the complete file (incl. magic bytes, end of block markers and CRCs) created by the Rust reference implementation.

The files are generated with

    cargo run -- test-vectors test-vectors

and must not be edited manually. `cargo test` fails if they don't match the current Rust encoder.

## Format

Line-based text, one keyword per line:

    # comment
    time_unit <code>                   TimeUnit field
    time_zone <code>                   TimeZone field (-64 to 63)
    value_format 0x<code>              ValueFmt field
    channels <n>                       number of channels
    max_block_size <bytes>             maximum size of a block (without file framing)
    repeat_metadata <0|1>              metadata in every block or only in the first one
    metadata <type> <value>            ancillary header extension (both in hex)
    sample <time> <value> ...          input sample, one value per channel
    block <hex>                        expected block
    file <hex>                         expected file

Values are decimal integers (integers, booleans as 0/1), bit patterns in hex with `0x` prefix (floats, doubles) or `-` for missing values.

## Encoder behavior

Besides valid blocks according to the specification, the expected output requires the same encoding decisions as the reference implementation:

- Samples with the same timestamp as the previous sample are discarded.
- A new block is started if the timestamp is before the previous one or more than 2^63 - 1 after the `StartTime` of the block.
- A new block is started if the next sample is not guaranteed to fit into the current block: the exact size of the finished block (incl. pending values) plus 10 bytes for a timestamp tag, 10 bytes for a pending RLE count and the maximum size of each value (10 bytes for integers and booleans, 5 for floats, 9 for doubles) must not exceed the maximum block size.
- Integer and boolean values are collected in groups of 8 for bit-packing. A group is stored packed if `1 + bit width` is less than the size of the values stored individually (where each run of unchanged values counts as 1 byte, a run continuing a pending RLE count as 0 bytes, and timestamp tags are not counted). Otherwise, the first value is stored individually and the next value is added to the group. A value with a timestamp change ends the current group (its values are stored individually) and starts a new one, a missing value or a float ends the group.
- The metadata is stored in the first block, and in all other blocks only if `repeat_metadata` is set.
