---- MODULE WitnessCount ----
EXTENDS Naturals
VARIABLE x

S == {1, 2, 3}

Init == x = 0

Early ==
    /\ x < 3
    /\ \A a \in S : (a > 1) => \E b \in S : b # a /\ b > 0
    /\ \/ \E c \in S : c > x
       \/ x < 2
    /\ x' = x + 1

Late ==
    /\ x' = x + 1
    /\ x < 3
    /\ \E b \in S : b > 1
    /\ \A a \in S : a > 0 => (\E b \in S : b >= a)

Next == Early \/ Late

Spec == Init /\ [][Next]_x
====
