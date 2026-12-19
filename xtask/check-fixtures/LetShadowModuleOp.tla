---- MODULE LetShadowModuleOp ----
EXTENDS Naturals, TLC
S == INSTANCE Sequences
F == INSTANCE FiniteSets
VARIABLES x, s
Init == x = 0 /\ s = <<>>
Next == /\ x < 3
        /\ x' = x + 1
        /\ s' = S!Append(s, LET Len(q) == 40 + x IN Len(s))
Arity0 == LET Len == 7 IN Len
Inv == /\ PrintT(<<"let1", LET Len(q) == 99 IN Len(s)>>)
       /\ PrintT(<<"let0", Arity0>>)
       /\ PrintT(<<"card", LET Cardinality(q) == 5 IN Cardinality({x})>>)
       /\ PrintT(<<"modcard", F!Cardinality({1, 2}), S!Len(s)>>)
       /\ S!Len(s) <= 3
====
