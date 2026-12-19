# Reading a diagnosis

[Quick start](../README.md) · [Usage and engine protocol](usage.md)

A perft count is the number of legal move sequences of exactly the requested length. A divide groups those sequences by their first move. At depth 1, every legal move contributes one node. At depth 2, each count is the number of legal replies to that move.

mgencheck checks every move key and its node count, even when both totals agree. Equal counts within a branch can still hide errors that cancel each other out. It reloads a differing branch as a FEN and reduces the remaining depth by one until it finds a move-list discrepancy, a bad count at depth 1 or a change in the engine's result after reloading.

For example, one engine disagreed at depth 3 after `a2a3 e7e5`. You can start there directly.

```sh
mgencheck ./myengine --fen "rnbqkbnr/pppp1ppp/8/4p3/8/P7/1PPPPPPP/RNBQKBNR w KQkq e6 0 2" --depth 3
```

The first branch led to this report.

```text
Move lists differ at depth 1.
Moves played: d2d3 f8b4
FEN: rnbqk1nr/pppp1ppp/8/4p3/1b6/P2P4/1PP1PPPP/RNBQKBNR w KQkq - 1 3
White to move. The Black bishop on b4 is giving check to the king on e1.
Legal replies listed by your engine: blocks 5/5, captures of the checker 0/1.
Missing move a3b4 (White pawn) — expected 1 node, no row reported.
  Legal: axb4 (capture of the checker). Captures the Black bishop on b4.
  After a3b4, the White king on e1 is safe.
  Black has 26 legal replies.
  Resulting FEN: rnbqk1nr/pppp1ppp/8/4p3/1P6/3P4/1PP1PPPP/RNBQKBNR b KQkq - 0 3
  Suggested check: Inspect captures of the checking piece in the check-evasion mask and the capture generator.
Repeat after reload: identical counts for every move key on both runs.
```

In this excerpt, the first FEN is the board **before** the discrepancy. Re-run that FEN with `--depth 1 --verbose` to see all immediate replies. The resulting FEN shows the reference board after a missing legal move. For unexpected moves, the report can identify blockers, attackers, pin lines, invalid castling, en passant and promotion errors.

## Automatic follow-up checks

mgencheck repeats each reported divide in the same engine process. If the answer changes, the report highlights which rows changed and skips the nearby comparisons for that unstable result. A matching repeat cannot erase the first mismatch.

If a failing divide exactly matches the reference from the previous depth, mgencheck suggests checking depth parsing and recursion limits. Automatic runs reuse the earlier result for this check.

The report also checks for exact patterns across the whole divide. These include mirrored or reversed move coordinates, correct counts assigned to different keys, a one-node error on every branch and a deeper divide that lists one node for every move. These observations can help locate indexing, notation and counting errors.

For a stable move discrepancy, mgencheck looks for up to two other boards where the suspect move can be checked at the same depth. It tries changing one of the last four moves, preferring alternatives from the same square, then replays the remaining moves if legal. The report shows the changed move, up to four recent plies and the resulting FEN. All random boards and some suite cases include the moves leading to the board. A FEN alone supplies no prior moves. When history is limited, mgencheck can also consider up to 512 legal two-ply continuations to find comparable boards.

The comparison keeps the side to move, source piece, pin status, number of checks and move category or violation type comparable. The reference selects the boards before querying the engine. If none qualify, the report says so.

The suite reaches the example above by playing `a2a3 e7e5 d2d3 f8b4` from `startpos`. With that history available, changing `d2d3` to `d2d4` or `e7e5` to `e7e6` can preserve the bishop check. One engine produced the following pattern.

```text
Across comparable positions including the original
  a3b4 was missing in 3/3 distinct positions tested.
Legal replies listed by your engine: blocks 15/15, captures of the checker 0/3.
```

This points to captures of a checking piece as a useful test case. The counts include counterexamples and apply only to the boards tested. When comparing branch counts, mgencheck treats undercounts and overcounts as different symptoms. A divide cannot prove whether the engine omitted the move during generation, filtering or printing.

## Move generation, making moves and undoing moves

After a mismatch, mgencheck starts a separate copy of the engine to check whether the result depends on how the position was reached or what search ran previously. No extra commands are needed from the user.

| Observation | What to check first |
| --- | --- |
| The same move is missing at depth 1 on a directly loaded board and after playing the last move | Move generation, legality filtering and UCI printing. The filter itself may use make/unmake. |
| All legal keys are present at depth 1 but some counts differ from one | Leaf counting, accumulation and printing |
| Loading the child FEN works but playing the last move fails twice | UCI move parsing and incremental updates during make |
| Playing the last move works but loading the child FEN fails twice | FEN parsing and reconstruction of derived state |
| Both child setups agree with the reference but the parent branch count is wrong | Recursive perft, sibling state restoration, cached counts and bulk counting |
| The depth-1 divide changes after a deeper search, twice, and recovers on reload | Incomplete undo or other state retained between commands, especially when two consecutive shallow searches agree |

The restoration check compares depth 1 before the search, immediately afterwards **without sending another position command**, and after reloading. A changed result triggers a repeat and, where possible, a shallow control. If the changed rows match the legal replies from a particular child, the report flags that move for inspection. Different boards can have identical replies.

When a preceding move is known, mgencheck also compares `position … moves <move>` with the resulting FEN at the same remaining depth. It lists the expected changes to pieces, castling rights, en passant and clocks. If replay appears to return the parent's move keys, check whether the engine accepts the UCI `moves` suffix.

Each isolated check shares one `--timeout` budget across startup and its commands. Unsupported replay, a failed second process or a timeout leaves the original comparison intact. These checks consume no additional report slots and stay within the original depth.

**UCI cannot prove a particular undo bug.** An engine can reset its board before responding or corrupt state only between siblings. To confirm a suspected leak, save the position before each make in a debug build. Immediately after undo, compare all pieces and bitboards, side to move, king squares, rights, en passant, clocks and stack depth. Recompute the position hash independently and stop at the first difference.

## Trace and run summaries

The default budget is five diagnostic positions per run. A suite normally takes one example per failing starting position and skips that position at greater depths. A single FEN can use the budget on multiple branches at its first failing depth, giving other root moves a turn before revisiting siblings.

Multiple discrepancies on one board count as one report. Reloads and nearby checks consume no extra trace slots. If the main trace reaches a nearby board already used to verify the same discrepancies, identical results at the same depth count once. A changed answer or a conflict with the parent branch count gets a fresh investigation. Several reports can still reflect the same code defect.

The run summary lists up to 20 examples. The trace retains the details of additional reports. The summary gives the failing starting positions, depths, symptoms and diagnostic FENs. The detailed trace includes every root difference. Signed differences are engine minus reference. Each divide shows shortfall and excess separately because opposite errors can cancel in the total.

* A missing row subtracts its reference count. An unexpected row adds its engine count.
* At depth 1 every legal move contributes one node. A different count points to counting or output behaviour.
* A legal move that ends the game before the requested depth can have zero descendants. Omitting that row changes the move list without changing the total.
* If a parent count differs from the total after loading the child FEN, inspect move application, undo, FEN loading and repeatability.
* Untraced branches contribute their remaining net difference. Matching branch counts can still hide offsetting errors further down the tree.
