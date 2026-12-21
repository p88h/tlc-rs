---- MODULE LazyArgLiveness ----
EXTENDS Naturals, TLC
VARIABLE x

G(a) == <<x, a>>
P(z) == z[1] >= 0
Init == x = 0
Next == x' = (x + 1) % 2
Spec == Init /\ [][Next]_x
Inv == TLCGet(2) = 99
Prop == []<>(P(G(IF TLCSet(2, 99) THEN 7 ELSE 8)))
====
