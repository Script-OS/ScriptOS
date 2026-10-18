# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 22 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The Native ABI field is an independent literal `22` in each generator. Both original CLI
generators ran twice with `-B`; paired outputs match. The fixture outputs hash
to interface contract `6b6fecffb4263f0aefa4e43f5da1af6ca62d132d40c5d1f90c3897e7a7e616dc` and
package manifest `a3e1e6157b9dafcd524107d51857cf3817ac74c03b5670ac77a268afb296c7dd`. The
`package-manifest-v2.py` object hashes and interface digest are fixed test values. The
manifest fixture is a complete independent declaration vector, not a signed package or a claim
that its referenced objects are present.

The Native21 preimages were independently reproduced before changing either generator.
Their outputs and the Native22 generation receipts are retained under
`target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/`. Only each original ABI field changes;
the tests retain Native18/19/20 rejection and add Native21 rejection without relaxing parsers.
