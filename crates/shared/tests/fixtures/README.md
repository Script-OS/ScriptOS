# Shared wire fixtures

These files are independent wire examples used by `shared` parser and encoder tests. The Python
generators write only the fixture bytes. They do not build an ELF, verify object hashes, establish
provenance, create signatures, or use a signing secret.

Regenerate the current exact Native ABI 25 interface contract and complete package manifest with:

```sh
python3 interface-contract-v1.py
python3 package-manifest-v2.py
```

The current Native ABI field is an independent literal `25` in each generator. Prior Native24
outputs hash to interface contract `3b33c551a4a34edf92350b468a89c5c9fff786dbcbafad1233c1691c90129efa`
and package manifest `ae157c7ca60fbb7b44c9f163b2ab0be7fe041c25e815d6daf5a89f5e687ddfcc`. The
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


Native25 uses explicit ABI literal `25` in both independent generators. Compared with the
preserved Native24 fixtures, only interface offset 36 and package-manifest offset 1712 change from
`24` to `25`; all other bytes and both lengths are identical. The paired Native25 generator receipts
and byte comparison are under `target/evidence/m1-20261019/native-initial-consumer-v1/native25-shared-fixture-alignment-v1/`.
The new Native25 fixture hashes are:

- `interface-contract-v1.bin`: 1081 bytes, SHA-256 `e91aa0ee38415e9615dd2267e679695957e3c4f2cb56b38671e0a17995809d14`
- `package-manifest-v2.bin`: 2672 bytes, SHA-256 `4310f598bf8acf53976139ca3b32372a86bc2d33cbf754862a9e3a569424610b`
