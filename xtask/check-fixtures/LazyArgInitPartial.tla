---- MODULE LazyArgInitPartial ----
EXTENDS Naturals, TLC
VARIABLES x, y
G(a) == <<x, a>>
Init == y = G(Print("ip", 7)) /\ x = 0
Next == UNCHANGED <<x, y>>
====
