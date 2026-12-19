---- MODULE Counter ----
EXTENDS Naturals, TLC
VARIABLE x
Init == x = 0
Next == x < 4 /\ x' = x + 1
Spec == Init /\ [][Next]_x
Done == TRUE
Drained == TLCGet("stats").queue = 0
Counted == LET s == TLCGet("stats") IN
    /\ s.distinct = 5 /\ s.diameter = 5 /\ s.initial = 1 /\ s.generated = 5 /\ s.queue = 0
Shown == PrintT(<<TLCGet("stats").distinct, TLCGet("stats").generated, TLCGet("stats").diameter>>)
Miscounted == TLCGet("stats").distinct = 4
Small == x < 2
NotBoolean == 7
====
