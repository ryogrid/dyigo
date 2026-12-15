# O2.9 Polls in loops once per many rounds: not done

Status: dropped after measurement. Item 9 of "O2 Optimisations at the level of Go" in TODO.md; section 9 of
design/go-appricable-optimization-methods.md (strip mining).

## The question

Loops get a poll in each round (design/04-runtime.md, "Stack checks and polls"): `cmp %fs:0x70, %rsp; jbe`, one fused operation with a load.
Strip mining would run an inner loop of, say, 1024 rounds without a poll inside an outer loop with one.

## Measurements

- Without any polls in loops at all (an experiment that is not correct: long loops could then delay a collection without bound), the
  instructions of goopg go down by 1.5 % in TPC-H and 2.3 % in `pgbench -S`. That is the most that any variant could give.
- In the tight loops where it would matter most, the polls cost nothing measurable: the benchmark of O2's bounds checks (a sum, a dot
  product, an addition and a stencil over 1000 elements) runs as fast without polls; vectorised loops poll once per vector round, and the
  poll is one operation next to many.
- Strip mining keeps a poll per 1024 rounds and adds a counter or a second loop. The counter (`dec; jz`) is one fused operation, like the
  poll; a nest of loops adds code and a second exit test. Neither saves anything per round in loops that LLVM does not vectorise, which are
  those whose body is large compared to the poll.

What the 1.5 % consists of is the many short loops of goopg (a few rounds each), where a poll is as cheap as its replacement.

## Decision

Not built: the safe variants gain nothing measurable, and the variant that gains (no polls) is not safe. If polls ever matter, the place
to look is loops whose trip count LLVM knows to be small, which place-safepoints already leaves without a poll (`-spp-counted-loop-trip-width`,
32 bits); a check of the trip count in front of loops whose count is only known at run time would extend that to them.
