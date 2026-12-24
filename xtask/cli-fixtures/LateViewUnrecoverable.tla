---- MODULE LateViewUnrecoverable ----
EXTENDS Naturals, TLC
CONSTANTS s1, s2
VARIABLES x, p, h
vars == <<x, p, h>>
S == {s1, s2}
Init == x \in 0..2 /\ p \in S /\ h = 0
A0 == TRUE /\ x' = x /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' = 1 - h
A1 == (h = 1) /\ x' = x /\ p' \in S /\ h' = 0
A2 == (p # s1 /\ p # s2) /\ x' = (x + h) % 3 /\ p' = p /\ h' \in {0,1}
A3 == (h = 0) /\ x' = x /\ p' = p /\ h' = h
Next == A0 \/ A1 \/ A2 \/ A3
Spec == Init /\ [][Next]_vars /\ SF_vars(A1)
Perms == Permutations(S)
V1 == <<x, p>>
V2 == <<p, h>>
Prop0 == (h = 1) ~> (h = 1 /\ h = 0)
Prop1 == []<>(p = s2) => []<>(p = s2)
====
