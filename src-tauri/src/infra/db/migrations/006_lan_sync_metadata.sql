-- Mimir LAN Sync soft-delete metadata (PRAGMA user_version = 6)
-- Additive columns (`deleted_at`) are applied idempotently via post_hook in migrator.rs
-- so re-running or upgrading from v5 never fails with duplicate column errors.
SELECT 1;
