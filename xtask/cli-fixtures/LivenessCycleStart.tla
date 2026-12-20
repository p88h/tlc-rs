---- MODULE LivenessCycleStart ----
EXTENDS Naturals, TLC
CONSTANTS s1, s2
VARIABLES x, p, h
vars == <<x, p, h>>
S == {s1, s2}
Init == x \in 0..2 /\ p \in S /\ h = 0
A0 == (x = 2) /\ x' = (x + h) % 3 /\ p' = p /\ h' = h
A1 == TRUE /\ x' = (x + h) % 3 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' = 0
A2 == (x = 0 /\ x # 2) /\ x' \in 0..2 /\ p' \in S /\ h' = 1 - h
A3 == (p = s2 \/ p = s1) /\ x' = (x + 1) % 3 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' = 0
Next == A0 \/ A1 \/ A2 \/ A3
Spec == Init /\ [][Next]_vars /\ WF_vars(A1) /\ SF_vars(A3) /\ WF_vars(Next)
Perms == Permutations(S)
V1 == <<x, p>>
V2 == <<p, h>>
Prop0 == (h = 1 \/ h = 0) ~> (x = 1 \/ p # s2)
====
