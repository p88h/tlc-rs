---- MODULE InstanceOverrideBindInner ----
EXTENDS Naturals, Sequences
CONSTANT F(_)
VARIABLE y
K == F(<<y, y>>)
L(s) == LET t == <<s, y>> IN F(t) + 0
N == {F(<<i>>) : i \in {y, y + 1}}
====
