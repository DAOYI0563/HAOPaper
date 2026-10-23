# Rubric: policy-lifecycle

- [ ] 草稿状态为 draft；写入 `{"passed":true}` 后为 evaluated。
- [ ] 晋升第一个变体后为 promoted。
- [ ] 晋升第二个同 kind 变体后，第一个为 superseded，第二个为 promoted。
- [ ] 回滚第二个后为 rolled_back，理由保留。
