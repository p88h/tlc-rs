---- MODULE RecOpPrimed ----
EXTENDS Naturals
VARIABLES x, y, z, w, u
RECURSIVE Sum(_, _)
Sum(s, i) == IF i = 0 THEN s ELSE s + Sum(s, i - 1)
Total(k) == Sum(k, 1) + k
Init == x = 0 /\ y = 0 /\ z = 0 /\ w = 0 /\ u = 0
Next == /\ x' = (x + 1) % 4
        /\ y' = Sum(x, 2)'
        /\ z' = Total(x)' + Sum(x, 1)
        /\ LET v == x IN w' = Sum(v, 1)'
        /\ \E b \in {x} : u' = Sum(b, 1)'
Inv == y = 3 * x /\ x < 3
====
