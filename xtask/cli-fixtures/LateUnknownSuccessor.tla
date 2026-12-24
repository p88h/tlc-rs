---- MODULE LateUnknownSuccessor ----
EXTENDS Naturals, TLC
CONSTANTS s1, s2
VARIABLES x, p, h
vars == <<x, p, h>>
S == {s1, s2}
Init == x = 0 /\ p \in S /\ h \in {0,1}
A0 == (h = 0) /\ x' = (x + 1) % 3 /\ p' \in S /\ h' = 1 - h
A1 == (h = 0 \/ h = 1) /\ x' = (x + 1) % 3 /\ p' = p /\ h' = 1
A2 == (p = s2) /\ x' = (x + 1) % 3 /\ p' = p /\ h' = 1 - h
A3 == TRUE /\ x' = 0 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' \in {0,1}
Next == A0 \/ A1 \/ A2 \/ A3
Spec == Init /\ [][Next]_vars /\ SF_vars(A0) /\ SF_vars(A2) /\ SF_vars(A3)
Perms == Permutations(S)
V1 == <<x, p>>
V2 == <<p, h>>
Prop0 == []<>(p = s2 \/ x = 2) => []<>(p # s2 /\ x = 2)
Prop1 == []((h = 0 /\ p # s1) => <>[](p # s2))
====
