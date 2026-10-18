# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 23 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The Native ABI field is an independent literal `23` in each generator. Both original CLI
generators ran twice with `-B`; paired outputs match. The fixture outputs hash
to interface contract `e11aa64c14f7c6b5e0c412b3436416fcdd1977c03169bb31d5dfba6b258461de` and
package manifest `dd652b6b67fd0c6cdb3f8534b0fdccb218757cc35306015acb17345fec8de426`. The
`package-manifest-v2.py` object hashes and interface digest are fixed test values. The
manifest fixture is a complete independent declaration vector, not a signed package or a claim
that its referenced objects are present.

The Native21 preimages were independently reproduced before changing either generator.
Their outputs and the Native22 generation receipts are retained under
`target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/`. Only each original ABI field changes;
the tests retain Native18/19/20 rejection and add Native21 rejection without relaxing parsers.

Native23 的独立 literal 由各原生成器各执行两次，public golden逐字相等；原Native22 golden和
新生成receipt保留于 `target/evidence/m1-20261018/ordinary-pm-progress-wire-design-v1/shared-goldens-v1/`。
此前Native21→22记录继续作为历史保存；本次不增加兼容decoder。
