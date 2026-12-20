---- MODULE LazyArgSubZ ----
EXTENDS Naturals
VARIABLE z
F(a, b) == b + 1
G == F(z, 1)
====
