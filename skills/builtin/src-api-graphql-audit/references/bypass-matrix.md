# API Governance Checklist
- Confirm OpenAPI security schemes match actual backend middleware enforcement.
- Confirm GraphQL queries enforce depth/complexity limits and field-level authorization.
- Confirm outbound webhook/callback URL parameters validate scheme and disallow internal/link-local ranges.
