# Enterprise Directory & Identity Hardening Checklist

## 1. Authentication & Kerberos Policy
- Audit service accounts with SPNs for weak encryption types (RC4/DES) and enforce AES-256 + gMSA rotation.
- Verify Kerberos pre-authentication is enabled across all user and service principals.
- Review unconstrained and constrained delegation settings; restrict delegation targets strictly.

## 2. Certificate Services (PKI / ADCS) Governance
- Inspect published certificate templates for risky enrollment flags (subject alternative name overrides paired with low-privilege enrollment).
- Verify certificate authority permissions (`ManageCA`, `ManageCertificates`) are restricted to dedicated PKI administrators.
- Enforce EPA (Extended Protection for Authentication) and HTTPS-only enrollment endpoints.

## 3. Tiering & Lateral Movement Controls
- Confirm Tier-0 assets (Domain Controllers, Identity Sync, PKI) block interactive logon from lower-tier hosts.
- Validate SMB signing, LDAP signing, and LDAPS channel binding across domain controllers.
- Monitor privileged group memberships (`Domain Admins`, `Enterprise Admins`, `Backup Operators`) for drift.
