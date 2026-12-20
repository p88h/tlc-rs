---- MODULE LazyArgSubstUnreadError ----
EXTENDS Naturals, TLC
VARIABLE x
I == INSTANCE LazyArgSubZ WITH z <- Assert(x > 5, "z was read")
Init == x = 0
Next == x' = x
Inv == I!G = 2
====
