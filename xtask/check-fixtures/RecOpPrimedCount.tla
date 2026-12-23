---- MODULE RecOpPrimedCount ----
EXTENDS Naturals, TLC
VARIABLES x, y, z
ASSUME TLCSet(1, 0)
RECURSIVE Sum(_)
Sum(n) == IF n = 0 THEN 0 ELSE n + Sum(n - 1)
Bump == TLCSet(1, TLCGet(1) + 1)
Init == x = 0 /\ y = 0 /\ z = 0
Next == /\ x' = (x + 1) % 2
        /\ y' = Sum(IF Bump THEN x ELSE 0)'
        /\ z' = 0
Inv == TLCGet(1) < 3
====
