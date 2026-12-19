---- MODULE OverrideOpMethod ----
EXTENDS Naturals, Sequences, TLC
VARIABLE x
Add(a, b) == a + b
Mul(a, b) == a * b
MyLen(q) == 0
Init == x = 1
Next == x < 20 /\ x' = Add(x, 2)
Inv == /\ PrintT(<<"add", Add(x, 3), "len", MyLen(<<x, x, x>>)>>)
       /\ x <= 20
====
