//! Evaluates the feature flags Cursor's local agent loop runs on.
//!
//! Cursor's agent host does not decide for itself which capabilities a model
//! gets. It asks the server, through `run_ready.prompt_model_metadata.feature_flags`,
//! and builds its toolset from the answer:
//!
//! ```text
//! if (featureFlags.enableGoalTools === true && ...) { tools.push(CreateGoal, UpdateGoal) }
//! ```
//!
//! When the map is missing Cursor keeps a pinned fallback where every
//! capability is `false`, which is why Goals, subagents, the browser tool and
//! the MCP file system stay hidden. Returning an empty map is therefore not
//! neutral: it is what turns those features off.
//!
//! This module carries the same flag table Cursor ships, so the gateway
//! evaluates every flag Cursor will read instead of leaving them unset.

use prost_types::{value::Kind, Value};

/// How Cursor declares a flag's value type.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FlagKind {
    Bool,
    Number,
    /// An enumerated value Cursor matches against a fixed list, e.g. the tool
    /// profile. Sent as a string; an unknown member is dropped client-side.
    Enum,
    Unserialized,
}

/// Every flag Cursor's agent host reads, with the value Cursor uses when the
/// server says nothing. An empty map and an all-false map are equivalent to the
/// client, so this table doubles as the floor.
pub const FEATURE_FLAGS: &[(&str, FlagKind, Option<&str>)] = &[
    ("codexCloudToolFiltering", FlagKind::Bool, Some("false")),
    (
        "projectRootCoordinatorPrompt",
        FlagKind::Bool,
        Some("false"),
    ),
    ("projectWorkerFilteredPrompt", FlagKind::Bool, Some("false")),
    ("projectSendMessageReplyTo", FlagKind::Bool, Some("false")),
    ("projectReplyThreads", FlagKind::Bool, Some("false")),
    ("sendMessageQuestions", FlagKind::Bool, Some("false")),
    (
        "projectCoordinatorWorkerFileLinks",
        FlagKind::Bool,
        Some("true"),
    ),
    (
        "projectCoordinatorCommunicationRules",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "projectCoordinatorTextAfterProgressReminder",
        FlagKind::Bool,
        Some("false"),
    ),
    ("sendMessageTurnEndCue", FlagKind::Bool, Some("false")),
    ("projectUsesTrackedTasks", FlagKind::Bool, Some("false")),
    ("projectsDisableEnvSetup", FlagKind::Unserialized, None),
    (
        "agentStorePathsAdvertisedInPrompt",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "serializeSubagentStatesAsBlobRefs",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "inlineSubagentStateSummaries",
        FlagKind::Bool,
        Some("false"),
    ),
    ("chunkedStepWrites", FlagKind::Bool, Some("false")),
    ("protectLoopSkillDescription", FlagKind::Bool, Some("false")),
    (
        "semanticSkillDescriptionTruncation",
        FlagKind::Unserialized,
        None,
    ),
    (
        "logSkillCatalogTruncationExposure",
        FlagKind::Unserialized,
        None,
    ),
    (
        "askQuestionSystemPromptGuidance",
        FlagKind::Bool,
        Some("true"),
    ),
    ("askQuestionDecisionGuidance", FlagKind::Bool, Some("false")),
    ("unattendedRunGuidance", FlagKind::Bool, Some("false")),
    ("promptContextUsageTree", FlagKind::Bool, Some("false")),
    ("planModePromptCitation", FlagKind::Bool, Some("false")),
    ("useNewPlanModePrompts", FlagKind::Bool, Some("false")),
    ("enableMCPFileSystem", FlagKind::Bool, Some("false")),
    ("enableAgentChatLinks", FlagKind::Bool, Some("false")),
    (
        "shiftDsv3McpFilesInstructionsToUserMsg",
        FlagKind::Bool,
        Some("true"),
    ),
    ("enableReadonlyShell", FlagKind::Bool, Some("false")),
    ("newConversationalSummary", FlagKind::Bool, Some("false")),
    ("slackConciseReplies", FlagKind::Bool, Some("true")),
    ("slackAskInThread", FlagKind::Bool, Some("true")),
    ("slackFirstPostAtFirstToken", FlagKind::Bool, Some("false")),
    (
        "slackEmptyStepAfterPostEndsTurn",
        FlagKind::Bool,
        Some("false"),
    ),
    ("useMinimalHarness", FlagKind::Bool, Some("false")),
    ("compactShellDescription", FlagKind::Bool, Some("true")),
    ("dropCustomPromptContext", FlagKind::Bool, Some("false")),
    (
        "enableComposer2CustomUserRules",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableTahomaUserRuleIntervention",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableDsv30226CommunicationV2",
        FlagKind::Bool,
        Some("false"),
    ),
    ("useGrok46CommunicationV2", FlagKind::Bool, Some("false")),
    (
        "singleLineSubagentDescriptions",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableVegaFrontendUserRuleIntervention",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableTahomaPlanCommitment", FlagKind::Bool, Some("false")),
    (
        "enableAffirmativePlanLanguage",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableComposer2CustomPlanModeFollowup",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableMatterhornPromptTweaks",
        FlagKind::Bool,
        Some("false"),
    ),
    ("cloudAgentContinualLearning", FlagKind::Bool, Some("false")),
    ("cloudAgentTmuxShellGuidance", FlagKind::Bool, Some("false")),
    ("sharedTerminalEnvSetup", FlagKind::Bool, Some("false")),
    (
        "cloudAgentAsyncInstallStatusPromptFix",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudAgentStartScriptStatusPrompt",
        FlagKind::Bool,
        Some("true"),
    ),
    (
        "cloudAgentMemoryBalloonPrompt",
        FlagKind::Bool,
        Some("false"),
    ),
    ("cloudAgentSelfHostedMachine", FlagKind::Bool, Some("false")),
    (
        "cloudAgentSelfHostedMyMachine",
        FlagKind::Bool,
        Some("false"),
    ),
    ("cloudAgentWindowsGuest", FlagKind::Bool, Some("false")),
    ("cloudAgentGhCliReadWrite", FlagKind::Bool, Some("false")),
    ("cloudAgentOriginCliStacking", FlagKind::Bool, Some("false")),
    ("backgroundComposerMultiPrs", FlagKind::Bool, Some("true")),
    ("interactivePrCodeTour", FlagKind::Bool, Some("false")),
    ("enableGoalTools", FlagKind::Bool, Some("false")),
    ("geminiNotificationAckTool", FlagKind::Bool, Some("false")),
    ("enableMessageReactions", FlagKind::Bool, Some("false")),
    (
        "enableShellBlockUntilMsComposer",
        FlagKind::Bool,
        Some("false"),
    ),
    ("closeStdin", FlagKind::Bool, Some("false")),
    (
        "disableTerminalOutputUiStreaming",
        FlagKind::Bool,
        Some("false"),
    ),
    ("shellCommandTimeoutMs", FlagKind::Number, Some("0")),
    (
        "goalUpdateKeepsActiveIdleStreak",
        FlagKind::Bool,
        Some("false"),
    ),
    ("createGoalRefusesActiveGoal", FlagKind::Bool, Some("false")),
    ("killShellProcessGroup", FlagKind::Bool, Some("false")),
    ("shellPatternsMatchPlainText", FlagKind::Bool, Some("false")),
    ("shellCommandReportsRefusals", FlagKind::Bool, Some("false")),
    ("refuseMediaGenerationInPlan", FlagKind::Bool, Some("false")),
    ("disableAbandonedStepAbort", FlagKind::Bool, Some("false")),
    (
        "privateInferenceEmptyMessageFix",
        FlagKind::Unserialized,
        None,
    ),
    ("longRunningJobs", FlagKind::Bool, Some("false")),
    ("userMessageTimestamps", FlagKind::Bool, Some("false")),
    ("localAgentMarkdownImages", FlagKind::Bool, Some("true")),
    ("agentPreviewCard", FlagKind::Bool, Some("false")),
    ("agentPreviewCardXmllint", FlagKind::Bool, Some("false")),
    ("appsPublishPill", FlagKind::Bool, Some("false")),
    (
        "appsPublishNeedsClientUpdate",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "dynamicToolsDirectToolRecovery",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "mcpSteerReleaseReadOnlyTools",
        FlagKind::Bool,
        Some("false"),
    ),
    ("mcpSymbolicToolCalls", FlagKind::Bool, Some("false")),
    ("mcpToolSearchDescriptions", FlagKind::Bool, Some("false")),
    ("enableExploreSubagent", FlagKind::Bool, Some("false")),
    (
        "enableExploreParentModelInheritance",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableBrowserSubagent", FlagKind::Bool, Some("false")),
    ("enableBrowserSubagentGating", FlagKind::Bool, Some("false")),
    ("enableShellSubagent", FlagKind::Bool, Some("false")),
    ("enableDebugSubagent", FlagKind::Bool, Some("false")),
    (
        "taskReportsEmptySubagentOutput",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableGrindSwarmSubagent", FlagKind::Bool, Some("false")),
    ("enableNestedSubagents", FlagKind::Bool, Some("false")),
    ("identicalToolCallHardStop", FlagKind::Bool, Some("false")),
    (
        "enableSubagentTaskDepthLimit",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "updateCurrentStepOnAllSubagents",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableWatchVideoInIdeSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableSlackVideoAttachments", FlagKind::Bool, Some("false")),
    (
        "enableCloudAgentVideoAttachments",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableSharedVideoSubagent", FlagKind::Bool, Some("false")),
    (
        "enableProjectChatFilesToStore",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableCiInvestigatorSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableBugbotSubagent", FlagKind::Bool, Some("false")),
    (
        "enableSecurityReviewSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableReviewAgentNaturalLanguageDescription",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableProactiveBugbotReviewSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableCoAuthoredByTrailer", FlagKind::Bool, Some("false")),
    ("enableEmptyResponseRetry", FlagKind::Bool, Some("false")),
    (
        "compactionSkipsSimulatedUserTurns",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableReadToolNegativeOffset",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableReadFileExplicitOffsetLimitDescription",
        FlagKind::Bool,
        Some("false"),
    ),
    ("nalToolCardAtName", FlagKind::Bool, Some("false")),
    (
        "enableSandboxSharedBuildCache",
        FlagKind::Bool,
        Some("true"),
    ),
    (
        "enablePastConversationExplorerSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    ("useClientSideSubagent", FlagKind::Bool, Some("false")),
    ("enableCloudAsyncSubagents", FlagKind::Bool, Some("false")),
    (
        "defaultSubagentsRunInBackground",
        FlagKind::Bool,
        Some("false"),
    ),
    ("subagentSupportInterrupt", FlagKind::Bool, Some("false")),
    ("allowResumeSelfFork", FlagKind::Bool, Some("false")),
    ("environmentParamForSubagent", FlagKind::Bool, Some("false")),
    (
        "requestedEnvironmentBuildParamForSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "taskCrossEnvironmentPlacementEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("taskRepoPlacementEnabled", FlagKind::Bool, Some("false")),
    (
        "taskRequestAccessRepoEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "taskRequestAccessEnvironmentEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloningFromRepoGrantsEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("babysitV2Prompt", FlagKind::Bool, Some("false")),
    ("prCreationForgeGuidance", FlagKind::Bool, Some("false")),
    ("enableMultitaskMode", FlagKind::Bool, Some("false")),
    (
        "enableAntiAskQuestionUserRule",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableAntiAskQuestionSysReminder",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableAntiAskQuestionToolDescription",
        FlagKind::Bool,
        Some("false"),
    ),
    ("askQuestionPromptMarkdown", FlagKind::Bool, Some("false")),
    ("enableBoundedSubagentAwait", FlagKind::Bool, Some("false")),
    ("enableAwaitForSubagents", FlagKind::Bool, Some("false")),
    ("fixClaudeSubagentAwait", FlagKind::Bool, Some("false")),
    (
        "cloudCoordinatorToolsEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudCoordinatorConnectScmEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudCoordinatorProgressEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("cloudCoordinatorTaskEnabled", FlagKind::Bool, Some("false")),
    (
        "cloudCoordinatorPlacementConsentEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudCoordinatorCrossEnvironmentPlacementEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudCoordinatorGrantRequestsWithheld",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudCoordinatorTypedSubagentsInBackground",
        FlagKind::Bool,
        Some("false"),
    ),
    ("cloudCoordinatorForkEnabled", FlagKind::Bool, Some("false")),
    (
        "cloudWorkerParentMessagingEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("cloudAgentHarnessEnabled", FlagKind::Bool, Some("false")),
    (
        "cloudCoordinatorCustomSubagentsEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudMidLevelParentMessagingEnabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableSetActiveBranch", FlagKind::Bool, Some("false")),
    ("enableConnectScm", FlagKind::Bool, Some("false")),
    ("scmAlreadyConnected", FlagKind::Bool, Some("false")),
    ("allowInteractiveMcpAuth", FlagKind::Bool, Some("false")),
    (
        "refuseMcpAuthForMissingServer",
        FlagKind::Bool,
        Some("false"),
    ),
    ("isServerOfEnabledPlugin", FlagKind::Unserialized, None),
    (
        "omitEditBeforeAfterFileStates",
        FlagKind::Bool,
        Some("false"),
    ),
    ("compactToolResultRecord", FlagKind::Bool, Some("false")),
    ("readBoundedDecodeDisabled", FlagKind::Bool, Some("false")),
    ("lazyRuleRepoCopyDedup", FlagKind::Bool, Some("true")),
    (
        "writeUnreadChangeGuardDisabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("omitEditDiffString", FlagKind::Bool, Some("false")),
    (
        "agentEditFindInclWhitespaceDual",
        FlagKind::Bool,
        Some("false"),
    ),
    ("overlapPreTurnStateSnapshot", FlagKind::Bool, Some("false")),
    ("skipPreTurnStateSnapshot", FlagKind::Bool, Some("false")),
    ("enableTrackedGitRepoState", FlagKind::Bool, Some("false")),
    (
        "enhancedBranchChangeReminder",
        FlagKind::Bool,
        Some("false"),
    ),
    ("workspaceFolderAdditions", FlagKind::Bool, Some("false")),
    ("boostSemanticSearch", FlagKind::Bool, Some("false")),
    (
        "gemini38ToolEfficiencyPrompt",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableCliReflectGeneralTool", FlagKind::Bool, Some("false")),
    (
        "cloudAgentProactiveTokenLimitError",
        FlagKind::Bool,
        Some("true"),
    ),
    (
        "cloudAgentProactiveSelfSummarization",
        FlagKind::Bool,
        Some("false"),
    ),
    ("summarizationGrowthGuard", FlagKind::Bool, Some("false")),
    ("omitTestingInstructions", FlagKind::Bool, Some("false")),
    (
        "grokCloudTestingInSystemPrompt",
        FlagKind::Bool,
        Some("false"),
    ),
    ("hasRestrictedEgress", FlagKind::Bool, Some("false")),
    ("agentTreeEgressNotice", FlagKind::Bool, Some("true")),
    ("videoReviewUnavailable", FlagKind::Bool, Some("false")),
    ("videoSubagentsUnavailable", FlagKind::Bool, Some("false")),
    ("computerUseV2SelfDrive", FlagKind::Bool, Some("false")),
    ("computerUseV2LinuxNative", FlagKind::Bool, Some("false")),
    ("computerUseV2WindowsNative", FlagKind::Bool, Some("false")),
    (
        "computerUseV2HandoffSubagent",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "computerUseV2HandoffBrowserOnly",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "computerUseV2StaleFrameCheck",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "computerUseV2HelperRecordingLines",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudAgentHeadlessBrowserDefault",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudAgentEgressAllowlistButtons",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "cloudAgentEnvSetupWithDockerfiles",
        FlagKind::Bool,
        Some("false"),
    ),
    ("generalizedEnvSetup", FlagKind::Bool, Some("true")),
    (
        "cloudAgentEnvCommandsAtAgentRoot",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "disableBackgroundTaskFollowUp",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableHookAdditionalContext", FlagKind::Bool, Some("false")),
    (
        "enableAgentStoreConflictNotices",
        FlagKind::Bool,
        Some("true"),
    ),
    (
        "agentStorePrincipalAutoMount",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "enableBackgroundTaskProgress",
        FlagKind::Bool,
        Some("false"),
    ),
    ("refuseWatchedShellWaits", FlagKind::Bool, Some("false")),
    ("frameSteeredUserTurns", FlagKind::Bool, Some("false")),
    (
        "goalRefusedToolCallsCountAsIdle",
        FlagKind::Bool,
        Some("false"),
    ),
    ("strictVideoInputImages", FlagKind::Bool, Some("false")),
    ("nalLoopDetection", FlagKind::Bool, Some("false")),
    ("bufferedSingleLineLoopScan", FlagKind::Unserialized, None),
    ("collectModelUxStats", FlagKind::Bool, Some("true")),
    ("disableDurableRunStateWrite", FlagKind::Bool, Some("false")),
    ("durableRunStateRead", FlagKind::Bool, Some("false")),
    ("replaceRe2js", FlagKind::Bool, Some("false")),
    ("agentReplaceGraymatter", FlagKind::Unserialized, None),
    (
        "rerenderUserInfoOnRequestContextRecovery",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "rerenderUserInfoOnTeamRulesChange",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "rerenderUserInfoOnWorkspaceRulesChange",
        FlagKind::Bool,
        Some("false"),
    ),
    (
        "deferUserInfoCatalogRerender",
        FlagKind::Bool,
        Some("false"),
    ),
    ("pinEpochToolCatalog", FlagKind::Bool, Some("false")),
    ("pinWorkerCapabilityCatalog", FlagKind::Unserialized, None),
    (
        "deferUserInfoTimeZoneRerender",
        FlagKind::Bool,
        Some("false"),
    ),
    ("connectorCatalogDriftUpdate", FlagKind::Bool, Some("false")),
    ("mcpConnectorTextFormatting", FlagKind::Bool, Some("false")),
    ("stripCredentialedUrls", FlagKind::Bool, Some("false")),
    ("subagentAttachmentFailFast", FlagKind::Bool, Some("true")),
    (
        "webFetchSpilledMarkdownTrimDisabled",
        FlagKind::Bool,
        Some("false"),
    ),
    ("enableGenerateVideo", FlagKind::Bool, Some("false")),
    (
        "semanticSearchReminderMinPatterns",
        FlagKind::Number,
        Some("5"),
    ),
    (
        "geminiVideoAttachmentInlineMaxBytes",
        FlagKind::Number,
        Some("15728640"),
    ),
    (
        "geminiVideoAttachmentSignedUrlMaxBytes",
        FlagKind::Number,
        Some("15728640"),
    ),
    (
        "agentStateRestoreBlobFetchConcurrency",
        FlagKind::Number,
        Some("32"),
    ),
    ("chunkedStepWriteMinValues", FlagKind::Number, Some("0")),
    ("writeBarrierTimeoutMs", FlagKind::Number, Some("0")),
    ("outputNotificationLimit", FlagKind::Number, Some("0")),
    ("steerPreemptIdleSampleGraceMs", FlagKind::Number, Some("0")),
    (
        "steerPreemptToolCallWriteGraceMs",
        FlagKind::Number,
        Some("0"),
    ),
    ("dynamicToolProfile", FlagKind::Enum, Some("all-static")),
    ("allowedTools", FlagKind::Unserialized, None),
    ("excludedTools", FlagKind::Unserialized, None),
    (
        "endTurnAfterSendMessageOnlyStep",
        FlagKind::Unserialized,
        None,
    ),
    ("endTurnOnFinalMessage", FlagKind::Unserialized, None),
    ("inheritOwnerTimeZone", FlagKind::Unserialized, None),
    ("sendMessageReplacePrevious", FlagKind::Unserialized, None),
    ("subagentExperimentGroup", FlagKind::Unserialized, None),
    ("getFeedbackRequestDetails", FlagKind::Unserialized, None),
    ("cliReflectGeneralConfig", FlagKind::Unserialized, None),
    ("cloudAgentStaleBuildGitRefs", FlagKind::Unserialized, None),
];

/// Builds the `feature_flags` map for `run_ready`.
///
/// `overrides` wins over the table: it is how a user toggles a capability and
/// how a model advertises a different profile. Unknown keys in the table are
/// skipped, and unknown keys in `overrides` are ignored, so a newer Cursor that
/// adds a flag cannot break an older gateway or the other way round.
pub fn evaluate(overrides: &[(String, String)]) -> std::collections::HashMap<String, Value> {
    use std::collections::HashMap;

    let mut values: HashMap<&str, String> = FEATURE_FLAGS
        .iter()
        .filter_map(|(name, _, default)| default.map(|value| (*name, value.to_string())))
        .collect();

    for (name, value) in overrides {
        // Preserve the declared type: a number flag sent as a JSON string would
        // be silently dropped by Cursor's wire parser.
        match FEATURE_FLAGS
            .iter()
            .find(|(known, _, _)| known == name)
            .map(|(_, kind, _)| *kind)
        {
            Some(FlagKind::Bool) => {
                let normalized = match value.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => "true",
                    _ => "false",
                };
                values.insert(
                    FEATURE_FLAGS
                        .iter()
                        .find(|(known, _, _)| known == name)
                        .map(|(known, _, _)| *known)
                        .expect("flag name"),
                    normalized.to_string(),
                );
            }
            Some(FlagKind::Number) => {
                if value.trim().parse::<f64>().is_ok() {
                    values.insert(
                        FEATURE_FLAGS
                            .iter()
                            .find(|(known, _, _)| known == name)
                            .map(|(known, _, _)| *known)
                            .expect("flag name"),
                        value.trim().to_string(),
                    );
                }
            }
            Some(FlagKind::Enum) => {
                values.insert(
                    FEATURE_FLAGS
                        .iter()
                        .find(|(known, _, _)| known == name)
                        .map(|(known, _, _)| *known)
                        .expect("flag name"),
                    value.trim().to_string(),
                );
            }
            // Unserialized flags are client-side only; sending them is a no-op.
            Some(FlagKind::Unserialized) | None => {}
        }
    }

    values
        .into_iter()
        .map(|(name, value)| {
            let kind = FEATURE_FLAGS
                .iter()
                .find(|(known, _, _)| *known == name)
                .map(|(_, kind, _)| *kind)
                .unwrap_or(FlagKind::Bool);
            (name.to_string(), to_prost(kind, &value))
        })
        .collect()
}

/// The profile that tells Cursor which tool layout to build.
///
/// `all-static` advertises every tool up front, which is the layout the BYOK
/// gateway can execute because it never has to call back for a tool's schema.
pub const DYNAMIC_TOOL_PROFILE: &str = "all-static";

fn to_prost(kind: FlagKind, value: &str) -> Value {
    let kind = match kind {
        FlagKind::Number => value
            .parse::<f64>()
            .map(Kind::NumberValue)
            .unwrap_or(Kind::BoolValue(false)),
        FlagKind::Bool => Kind::BoolValue(matches!(value, "true" | "1")),
        FlagKind::Enum => Kind::StringValue(value.to_string()),
        FlagKind::Unserialized => Kind::BoolValue(false),
    };
    Value { kind: Some(kind) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_flag_cursor_declares_is_evaluated() {
        let flags = evaluate(&[]);
        // Every table entry with a default must be present, otherwise Cursor
        // reads it as unset and keeps its pinned fallback.
        let expected = FEATURE_FLAGS
            .iter()
            .filter(|(_, kind, default)| *kind != FlagKind::Unserialized && default.is_some())
            .count();
        assert_eq!(flags.len(), expected);
        assert!(flags.contains_key("enableGoalTools"));
        assert!(flags.contains_key("dynamicToolProfile"));
    }

    #[test]
    fn bool_flags_are_sent_as_bools_and_numbers_as_numbers() {
        let flags = evaluate(&[("enableGoalTools".into(), "true".into())]);
        match &flags["enableGoalTools"].kind {
            Some(Kind::BoolValue(true)) => {}
            other => panic!("enableGoalTools must be a bool, got {other:?}"),
        }

        let flags = evaluate(&[("outputNotificationLimit".into(), "42".into())]);
        match &flags["outputNotificationLimit"].kind {
            Some(Kind::NumberValue(value)) => assert_eq!(*value, 42.0),
            other => panic!("expected a number, got {other:?}"),
        }
    }

    #[test]
    fn the_tool_profile_is_the_id_cursor_knows() {
        let flags = evaluate(&[("dynamicToolProfile".into(), DYNAMIC_TOOL_PROFILE.into())]);
        match &flags["dynamicToolProfile"].kind {
            Some(Kind::StringValue(value)) => assert_eq!(value, "all-static"),
            other => panic!("the profile is a string flag, got {other:?}"),
        }
    }

    #[test]
    fn unknown_overrides_are_ignored_rather_than_invented() {
        let flags = evaluate(&[("a_flag_this_build_does_not_know".into(), "true".into())]);
        assert!(!flags.contains_key("a_flag_this_build_does_not_know"));
    }

    #[test]
    fn capability_flags_can_be_turned_on() {
        let overrides = [
            ("enableGoalTools".to_string(), "true".to_string()),
            ("enableExploreSubagent".to_string(), "true".to_string()),
        ];
        let flags = evaluate(&overrides);
        for name in ["enableGoalTools", "enableExploreSubagent"] {
            assert!(
                matches!(flags[name].kind, Some(Kind::BoolValue(true))),
                "{name} must be on"
            );
        }
    }
}
