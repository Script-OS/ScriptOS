# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 20 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The Native ABI field is an independent literal `20` in each generator. The fixture outputs hash
to interface contract `ef42e794508af4562de370e4d6fb976ce532c5750c3bd1759af1610925d77c77` and
package manifest `21cf8cd08590264f79a0134930aa269e7e7a8d2cf7549a671c05b26129f1cc3f`. The
`package-manifest-v2.py` object hashes and interface digest are fixed test values. The
manifest fixture is a complete independent declaration vector, not a signed package or a claim
that its referenced objects are present.
