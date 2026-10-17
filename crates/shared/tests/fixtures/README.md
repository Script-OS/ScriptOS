# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 21 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The Native ABI field is an independent literal `21` in each generator. The fixture outputs hash
to interface contract `b150d97316077f529e01ef1d9705c31734f9134fb92d3a269183879dbcde6c97` and
package manifest `3e6a47e437cf35312f893b041fb79d8a9f97b8bde07b873f33b8bd21799b3d35`. The
`package-manifest-v2.py` object hashes and interface digest are fixed test values. The
manifest fixture is a complete independent declaration vector, not a signed package or a claim
that its referenced objects are present.
