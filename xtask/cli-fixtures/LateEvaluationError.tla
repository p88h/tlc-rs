---- MODULE LateEvaluationError ----
EXTENDS Naturals, TLC
CONSTANTS s1, s2
VARIABLES x, p, h
vars == <<x, p, h>>
S == {s1, s2}
Init == x = 0 /\ p \in S /\ h = 0
A0 == (h = 1) /\ x' = (x + 1) % 3 /\ p' = p /\ h' = h /\ Assert(~(p = s2 /\ h = 1 /\ x = 2), "boom")
A1 == (x = 2) /\ x' = (x + 1) % 3 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' = 0
A2 == TRUE /\ x' = (x + 1) % 3 /\ p' = (IF h = 0 THEN p ELSE CHOOSE q \in S : q # p) /\ h' = 1 - h
A3 == (h = 0 \/ x # 2) /\ x' = x /\ p' = p /\ h' = h
Next == A0 \/ A1 \/ A2 \/ A3
Spec == Init /\ [][Next]_vars /\ WF_vars(A3) /\ WF_vars(Next)
Perms == Permutations(S)
V1 == <<x, p>>
V2 == <<p, h>>
Prop0 == []((p = s2) => <>[](p # s1))
Prop1 == []<>(h = 0)
====
