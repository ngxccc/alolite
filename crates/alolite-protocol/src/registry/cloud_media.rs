use super::{ApiDomain, CommandSpec};

pub const VERIFY: CommandSpec =
    CommandSpec::new(12740, ApiDomain::CloudApi, "/cloudmedia/queue/pc/verify");
// Declared in the upstream cloud enum, dispatched against authDomain at runtime.
pub const GET_VIEWER_KEY: CommandSpec =
    CommandSpec::new(12741, ApiDomain::Auth, "/api/getCloudViewerKey");
// Collides with auth::LOG_OUT_V2 (12743) because upstream isolates cloud commands in a separate map.
pub const DOWNLOAD_URL: CommandSpec =
    CommandSpec::new(12743, ApiDomain::CloudApi, "/cloudmedia/downloadurls/pc/v1");
pub const RESET_ZCLOUD: CommandSpec =
    CommandSpec::new(12744, ApiDomain::CloudApi, "/cloudmedia/queue/pc/reset");
pub const SUBMIT_MEDIA_EXT_INFO: CommandSpec = CommandSpec::new(
    12745,
    ApiDomain::CloudApi,
    "/cloudmedia/queue/pc/submitMediaExtInfo",
);
pub const SUBMIT_ERROR_INFO: CommandSpec = CommandSpec::new(
    12746,
    ApiDomain::CloudApi,
    "/zalocloudqos/realtimeqospcweb/v1/errorinfo",
);
pub const SUBMIT_ONBOARDING_INFO: CommandSpec = CommandSpec::new(
    12747,
    ApiDomain::CloudApi,
    "/cloudmedia/onboarding/pc/ack/v1",
);
pub const GET_MYCLOUD_USAGE: CommandSpec = CommandSpec::new(
    12748,
    ApiDomain::CloudApi,
    "/cloudmedia/info/pc/v1/usage-mycloud",
);
pub const GET_USAGE_V2: CommandSpec =
    CommandSpec::new(12749, ApiDomain::CloudApi, "/cloudmedia/info/pc/v2/usage");
pub const SUBMIT_VERIFY_ACTION: CommandSpec = CommandSpec::new(
    12750,
    ApiDomain::CloudApi,
    "/cloudmedia/onboarding/pc/ack/v2",
);
pub const GET_UPLOAD_URL: CommandSpec = CommandSpec::new(
    12752,
    ApiDomain::CloudApi,
    "/zalocloud/migration/v1/getuploadurl",
);
pub const MIGRATE_RECENT: CommandSpec = CommandSpec::new(
    12753,
    ApiDomain::CloudApi,
    "/zalocloud/migration/v1/migraterecent",
);
pub const CLOUD_INFO: CommandSpec = CommandSpec::new(
    12754,
    ApiDomain::CloudApi,
    "/zalocloud/cloudinfopcweb/v1/info",
);
pub const QOS_ALL_QUEUE: CommandSpec = CommandSpec::new(
    12755,
    ApiDomain::CloudApi,
    "/zalocloudqos/cloudqueue/pc/v1/qosallqueue/file",
);
pub const CLOUD_SETTINGS: CommandSpec = CommandSpec::new(
    12756,
    ApiDomain::CloudApi,
    "/cloudmedia/info/pc/v1/cloud-settings",
);
pub const FAMILY_PROFILE: CommandSpec = CommandSpec::new(
    12757,
    ApiDomain::CloudFamilyApi,
    "/zfamily/pc/family-profile/v1/family",
);
pub const FAMILY_USAGE: CommandSpec = CommandSpec::new(
    12758,
    ApiDomain::CloudApi,
    "/cloudmedia/info/pc/v1/family-usage",
);
// Declared in the upstream cloud enum, dispatched against authDomain at runtime.
pub const FAMILY_VIEWER_KEY: CommandSpec =
    CommandSpec::new(12759, ApiDomain::Auth, "/api/getFamilyViewerKey");
// Declared under CLOUD_API; upstream wrapper calls the dev host in 26.12.20.
pub const CANCEL_SUBSCRIPTION: CommandSpec = CommandSpec::new(
    12760,
    ApiDomain::CloudApi,
    "/cloudmedia/info/v1/cancel-subscription",
);
pub const VERIFY_V2: CommandSpec =
    CommandSpec::new(12761, ApiDomain::CloudApi, "/cloudmedia/queue/pc/verify");
