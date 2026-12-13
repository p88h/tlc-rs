---- MODULE SlowFilter ----
EXTENDS Naturals, FiniteSets
VARIABLE x
Big == {f \in [1..5 -> 1..121] : f[1] > 1000}
Init == /\ x = 0
        /\ Cardinality(Big) = 0
Next == x' = x
====
