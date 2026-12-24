---- MODULE StutteringCycleState ----
EXTENDS Naturals, TLC
CONSTANTS s1, s2
VARIABLES x, p, h
vars == <<x, p, h>>
S == {s1, s2}
Init == x = 0 /\ p \in S /\ h = 0
A0 == (x # 2 \/ p # s2) /\ x' = (x + 1) % 3 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' = 1 - h
A1 == (x = 1) /\ x' = (x + 1) % 3 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' \in {0,1}
A2 == TRUE /\ x' = (x + 1) % 3 /\ p' = p /\ h' = 1 - h
A3 == (p = s1 /\ p = s1) /\ x' = (x + h) % 3 /\ p' = p /\ h' = 1
Next == A0 \/ A1 \/ A2 \/ A3
Spec == Init /\ [][Next]_vars /\ SF_vars(A0) /\ WF_vars(A1) /\ SF_vars(A2) /\ WF_vars(A3)
Perms == Permutations(S)
V1 == <<x, p>>
V2 == <<p, h>>
Prop0 == []((h = 0) => <>[](p = s2 /\ x = 1))
Prop1 == <>(h = 1 /\ p # s1)
====
