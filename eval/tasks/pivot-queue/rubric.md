# Rubric: pivot-queue

- [ ] 请求后状态为 pending，actor 为 system。
- [ ] 批准后状态为 approved，choice 为 approve，actor 为 local_user，decided_at 存在。
- [ ] 拒绝后状态为 rejected，理由保留；再次处理返回错误。
