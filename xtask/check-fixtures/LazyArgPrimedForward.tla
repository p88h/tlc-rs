---- MODULE LazyArgPrimedForward ----
EXTENDS Naturals, TLC
VARIABLES x, y
Bump == TLCSet(1, TLCGet(1) + 1)
Pair(b) == <<b, b>>
Fwd(a) == Pair(a)
Init == x = 0 /\ y = 0 /\ TLCSet(1, 0)
Next == x = 0 /\ x' = 1 /\ y' = Fwd(IF Bump THEN x ELSE 0)'[2]
Inv == x = 0 \/ TLCGet(1) = 2
====
