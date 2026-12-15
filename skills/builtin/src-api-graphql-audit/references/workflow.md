# Workflow: SRC OpenAPI & GraphQL Audit
1. Parse uploaded or authorized OpenAPI/Swagger/GraphQL schemas via `scripts/audit_helper.py`.
2. Sync extracted endpoints and parameters into `asset_nodes`.
3. Audit DTO binding allowlists, response field minimization, and GraphQL resolver authz.
4. Archive reproducible request/response pairs with SHA-256 digests for JEV review.
