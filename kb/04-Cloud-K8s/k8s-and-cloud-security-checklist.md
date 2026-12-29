# Cloud Native & Kubernetes Security Audit Checklist

## 1. Control Plane & API Server Baseline
- Verify anonymous authentication (`--anonymous-auth=false`) and RBAC authorization mode (`--authorization-mode=Node,RBAC`).
- Audit `ClusterRoleBinding` and `RoleBinding` for overly broad `cluster-admin`, `secrets` read, or `pods/exec` grants.
- Confirm audit logging and admission controllers (`PodSecurity`, OPA Gatekeeper / Kyverno) are active.

## 2. Workload & Container Isolation
- Check pods for `privileged: true`, `hostPID`, `hostIPC`, `hostNetwork`, or dangerous Linux capabilities (`CAP_SYS_ADMIN`, `CAP_NET_RAW`).
- Verify `automountServiceAccountToken: false` on workloads that do not require Kubernetes API access.
- Audit mounted host paths (especially container runtime sockets and node credential directories).

## 3. Cloud Metadata & IAM Least Privilege
- Confirm IMDSv2 hop limits and metadata concealment policies are enforced on cluster nodes.
- Review workload identity bindings (IRSA / Workload Identity Federation) for least-privilege scopes.
- Validate network policies restrict egress to metadata endpoints and internal management planes.
