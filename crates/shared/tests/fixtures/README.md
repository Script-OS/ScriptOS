# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 17 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The `package-manifest-v2.py` object hashes and interface digest are fixed test values. The
manifest fixture is a complete independent declaration vector, not a signed package or a claim
that its referenced objects are present.
