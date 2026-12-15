# O2.6 Switches over constant strings

Status: reviewed (see "Review" at the end), being built. Item 6 of "O2 Optimisations at the level of Go" in TODO.md; section 8 of
design/go-appricable-optimization-methods.md (switch simplification, lowering to jump tables or search trees).

## Now

`Lower::switch` (crates/lower/src/stmt.rs) tests the cases one by one in the order of the source:
`if Compare(Eq, t, "case") { goto L }`, where `t` is a temporary holding the tag. A comparison of strings compares the lengths and, if
they are equal, the bytes (`memcmp` with a constant length, which LLVM turns into a few loads and compares). Integer switches are fine:
LLVM turns chains of comparisons with constants into a `switch`. For strings it cannot, so a switch over 40 keywords makes up to 40
comparisons of lengths and every comparison of bytes for the cases of the same length. gc sorts the cases by length and value and
searches them (`exprSwitch.flush` in cmd/compile/internal/walk/switch.go): a binary search on the length, then `cmpstring`.

## Idea

In the emitter, like the type switches of O2.4: a run of at least 6 consecutive statements `If(Compare(Eq, Var t, Str(s)), [Goto(L)], [])`
with the same string variable `t` (a `Label` or anything else ends the run) becomes

```
switch i64 len(t), label %after [ n -> %len_n ... ]       ; LLVM: a jump table or a search on the lengths
len_n, n <= 8:  w = load i(8n) from the data of t, align 1  ; exactly n bytes, the whole string
                if w == word(s1) goto L1; if w == word(s2) goto L2; ...   ; LLVM makes a switch of it
len_n, 9..16:   a = first 8 bytes, b = last 8 bytes (overlapping); compare both with the constants of each case
len_n, > 16:    the first word as above, and memcmp of the rest for the cases whose first word matches
                go on after the run
after: the statements after the run
```

Words are little-endian (`sum b[i] << 8i`), as on x86-64, and written as signed constants.

**Order and duplicates.** Go tests in the order of the source and the first match wins. With a tag, constant cases are distinct (duplicates are
compile errors); without one, `switch { case s == "a": ...; case s == "a": ... }` is legal and lowers to the same statements. So a
case equal to an earlier one of the run is left out, as in `type_switch`. Equal strings have equal lengths and words, so the remaining cases
can match at most once, and within a bucket they keep the order of the source anyway. Each comparison is an `icmp` of its own, not a
case of an LLVM `switch` on words, which avoids duplicate values when long strings share their first words.

The empty string has length 0, whose bucket needs no comparison of bytes. A `string(b)` tag (`Shared`) has a null pointer only when its
length is 0.

**Why not memcmp everywhere.** LLVM expands `memcmp` with a constant size only in the backend, after the optimiser; so chains of
`memcmp` never become a `switch`. Comparisons of loaded words do.

**Threshold.** 6 cases, as gc's search is only worth it with several; the number of distinct lengths and the largest bucket matter more, but
switches with few cases are cheap either way.

## Where

`Emit::stmts`, next to `type_switch`: `string_switch`. Lifetimes as there.

## Tests

tests/diff: switches with 5, 6 and 60 string cases; lengths 0, 1, 3, 5, 6, 7, 8, 9, 16, 17 and long ones sharing their first 8 bytes; bytes
0x80 and above; a switch without tag with duplicate cases and one testing two variables in turn; a non-constant case among constant ones;
`fallthrough` and a labelled `break`; an interface tag with string cases (not transformed); a `string(bytes)` tag; a switch in a loop;
a named string type; compared with gc. An IR check that `switch i64` appears. The test suites, and the instructions of goopg.

## Review

An agent reviewed the first version. Taken in: switches without tag can have duplicate cases, and the run must test one string
variable; for at most 8 bytes, the loaded word is the whole comparison, and 9 to 16 bytes take two words, instead of a search on the
first word only for buckets with many cases; `memcmp` chains do not become switches in LLVM. goopg has 358 switches with at least 6 string
cases, the largest with 411 (the builtin functions of the executor, by name). Branch weights of a profile are not given to the `switch`.
