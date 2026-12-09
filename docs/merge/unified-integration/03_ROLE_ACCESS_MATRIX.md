# Role and access policy
| Capability | VIP | Admin | Office Staff | Maytungkulin |
|---|---|---|---|---|
| Construction | Existing authorized view/decisions | Manage | Granted scope | Deny |
| General / Residential | General: existing Maintenance workspace view (routine and repair work, issues, schedule, history), internal records denied (D-07). Residential: deny by default | Manage | Granted scope | Deny |
| Financial | Authorized read-only | Manage | Granted read/write/approve separately | Deny |
| Workforce | Existing approved access only | Manage | Granted scope | Deny |
| Job orders | Existing approved access only | Manage | Granted scope | Own view/submit |
| Own profile | Own | Own | Own | Own; sensitive approval |
| Account/access/system administration | Deny | Manage | Deny by default | Deny |
| Appearance | Own | Own | Own | Own |

Role mapping (D-01, `reports/DECISION_LOG.md`): VIP = `VipClient`, Admin = `OfficeAdmin`; Office Staff and Maytungkulin are new roles. The existing `SiteMonitor` field role stays as a fifth role with today's defaults; new workspaces are denied to it by default.

Verify the five roles, retaining the audit's existing VipClient/OfficeAdmin/SiteMonitor accounts. Never map all legacy SiteMonitor accounts to Maytungkulin automatically. Produce per-account mapping preview without exposing credentials. Preserve existing role defaults where compatible; hard-deny financial access for Maytungkulin and all financial writes for VIP, even with overrides. Office Staff grants are least privilege, separately scoped to domain, category, zone, project and action. Enforce server-side on reads, writes, exports, attachments, search, WebSocket, aggregates and offline replay. Deny by default. Preserve last-admin protection, one-time setup, Argon2, session revocation, audit and forced password change. Test every role with direct API calls and cross-record IDs. No default real accounts in Git or normal startup.
