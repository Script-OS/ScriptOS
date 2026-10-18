# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 24 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The Native ABI field is an independent literal `24` in each generator. Both original CLI
generators ran twice with `-B`; paired outputs match. The Native24 outputs hash to interface
contract `3b33c551a4a34edf92350b468a89c5c9fff786dbcbafad1233c1691c90129efa` and package manifest `ae157c7ca60fbb7b44c9f163b2ab0be7fe041c25e815d6daf5a89f5e687ddfcc`. The
`package-manifest-v2.py` object hashes and interface digest are fixed test values. The
manifest fixture is a complete independent declaration vector, not a signed package or a claim
that its referenced objects are present.

The Native21 preimages were independently reproduced before changing either generator.
Their outputs and the Native22 generation receipts are retained under
`target/evidence/m1-20261018/ordinary-pm-discover-wire-v1/`. Only each original ABI field changes;
the tests retain Native18/19/20/21/22 rejection and add Native23 rejection without relaxing parsers.

Native23 的独立 literal 由各原生成器各执行两次，public golden逐字相等；原Native22 golden和
新生成receipt保留于 `target/evidence/m1-20261018/ordinary-pm-progress-wire-design-v1/shared-goldens-v1/`。
此前Native21→22记录继续作为历史保存；本次不增加兼容decoder。

Native24 的独立生成器各执行两次。相对保存Native23 golden，只有interface offset36和manifest offset1712的ABI字段23→24；字节前像、成对输出和命令上下文保留于 `target/evidence/m1-20261018/ordinary-completion-delivery-design-v1/shared-goldens-v1/`。
