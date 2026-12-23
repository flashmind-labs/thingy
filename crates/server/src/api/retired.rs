//! Fixed replies for apps that still send machine, project, research, coding-agent, chat sharing,
//! group chat or website sign-in requests to the server, and for the findings of the
//! improvement watcher, which is gone.

use super::{
    Reply,
    router::{Cx, Router, Sink, Uplink},
};
use crate::protocol::*;

pub(super) fn routes(router: Router) -> Router {
    router
        .call(machine::<StartCodexLogin>)
        .call(machine::<CancelCodexLogin>)
        .call(empty::<ListAgentHosts>)
        .call(machine::<ResumeAgentSession>)
        .call(machine::<StartAgentSession>)
        .call(machine::<PreviewAgentMachine>)
        .call(machine::<GetAgentSession>)
        .call(machine::<GetAgentSessionUsage>)
        .call(machine::<GetAgentSessionModes>)
        .call(machine::<GetAgentSessionTasks>)
        .call(machine::<SteerAgentSession>)
        .call(empty::<ListAgentImages>)
        .call(machine::<GetAgentFile>)
        .call(machine::<ListAgentModels>)
        .call(empty::<ListFoundFolders>)
        .call(empty::<ListProjectSessions>)
        .call(empty::<ListAgentSessions>)
        .call(machine::<AnswerAgentQuestion>)
        .call(machine::<AddBranchWorktree>)
        .call(machine::<ListCustomAgents>)
        .call(machine::<ListAgentHarnesses>)
        .call(machine::<UpdateAgentHarness>)
        .call(empty::<ReadAgentFiles>)
        .call(machine::<SyncAgentFiles>)
        .call(machine::<GetMachineSearch>)
        .call(machine::<SetMachineSearch>)
        .call(empty::<ListToolUpdates>)
        .call(machine::<UpdateMachineTool>)
        .call(empty::<ListMachineTraffic>)
        .call(empty::<ListMachines>)
        .call(empty::<ListSshHosts>)
        .call(machine::<UpdateMachine>)
        .call(machine::<GetMachineLog>)
        .call(empty::<ListUpdatableMachines>)
        .call(empty::<ListMachineDetails>)
        .call(empty::<ListMachineStats>)
        .call(machine::<CreateNodeToken>)
        .call(machine::<CopyProject>)
        .call(machine::<ImportProject>)
        .call(empty::<ListProjectForges>)
        .call(machine::<CreateProject>)
        .call(machine::<PreviewImport>)
        .call(machine::<FindImportFork>)
        .call(machine::<ListMachineFolder>)
        .call(empty::<ListHostRepos>)
        .call(machine::<ResolveSyncConflict>)
        .call(machine::<GetSyncSkipped>)
        .call(machine::<ListProjectBranches>)
        .call(machine::<StartBranchReview>)
        .call(machine::<CheckBranchReview>)
        .call(machine::<MergeReviewedBranch>)
        .call(empty::<ListTerminals>)
        .call(empty::<ListAllTerminals>)
        .call(machine::<StartTerminal>)
        .call(machine::<OpenTerminal>)
        .call(machine::<GetTerminal>)
        .call(machine::<CloseTerminal>)
        .call(empty::<ListWork>)
        .call(empty::<ListQuestions>)
        .call(machine::<GetWorkDiff>)
        .call(machine::<GetBranchDiff>)
        .call(machine::<ListWorkFolder>)
        .call(machine::<ListWorkTree>)
        .call(machine::<ReadWorkFile>)
        .call(machine::<WriteWorkFile>)
        .call(gone::<GetResearch>)
        .call(gone::<StopResearch>)
        .call(gone::<GetResearchPdf>)
        .call(empty::<ListResearches>)
        .call(empty::<ListPendingApprovals>)
        .call(gone::<GetProjectAgent>)
        .call(empty::<ListProjectTasks>)
        .call(empty::<ListProjectWorkers>)
        .call(gone::<UpdateProjectTask>)
        .call(gone::<StopProjectWorker>)
        .call(empty::<ListProjects>)
        .call(gone::<SetProjectSync>)
        .call(empty::<ListProjectSync>)
        .call(gone::<PinProject>)
        .call(empty::<ListImportedProjects>)
        .call(empty::<ListProjectMachines>)
        .call(empty::<ListProjectIssues>)
        .call(gone::<TrackProjectIssue>)
        .call(gone::<DismissProjectIssue>)
        .call(gone::<ListGitItems>)
        .call(empty::<ListGitHubAccounts>)
        .call(gone::<SaveGitHubAccount>)
        .call(gone::<SetDefaultGitHubAccount>)
        .call(gone::<PinProjectToTop>)
        .call(empty::<ListProjectsOnTop>)
        .call(empty::<ListProjectOverview>)
        .call(gone::<GetInstructions>)
        .call(gone::<SaveInstructions>)
        .call(empty::<ListInstructionsVersions>)
        .call(gone::<GetBranchReview>)
        .call(empty::<ListBranchReviews>)
        .call(gone::<DismissReviewFinding>)
        .call(gone::<FixReviewFindings>)
        .call(gone::<PostBranchReview>)
        .call(gone::<GetAgentAccounts>)
        .call(gone::<SaveAgentToken>)
        .call(gone::<RevokeAgentToken>)
        .call(empty::<ListProjectThreads>)
        .call(gone::<ReplyToThread>)
        .call(gone::<OpenThreadChat>)
        .call(empty::<ListThreadChats>)
        .call(empty::<ListProjectGroups>)
        .call(gone::<SaveProjectGroup>)
        .call(gone::<DeleteProjectGroup>)
        .call(gone::<RemoveMachine>)
        .call(gone::<RemoveProject>)
        .call(gone::<GetAgentImage>)
        .call(empty::<ListProjectSyncthing>)
        .call(empty::<ListProjectPullRequests>)
        .call(gone::<GetPullRequestHead>)
        .call(gone::<GetProjectThread>)
        .call(gone::<SaveHarnessSettings>)
        .call(gone::<GetProjectSyncDetail>)
        .call(gone::<PauseProjectSync>)
        .call(gone::<GetUsage>)
        .call(gone::<GetUsageReport>)
        .call(gone::<GetProjectLists>)
        .call(gone::<ListProjectRuns>)
        .call(gone::<GetProjectRun>)
        .call(gone::<GetSpendReport>)
        .call(gone::<ListProjectRunsAll>)
        .call(gone::<GetProjectRunOn>)
        .call(gone::<GetFlshSettings>)
        .call(gone::<SaveFlshSettings>)
        .call(empty::<ListHarnessSettings>)
        .call(gone::<SaveHarnessSettingsAll>)
        .call(gone::<CheckCredential>)
        .call(gone::<GetThreadDetail>)
        .call(gone::<GetLabeledProjectLists>)
        .call(gone::<ListLabeledGitItems>)
        .call(gone::<GetAgentThumb>)
        .call(gone::<MirrorImport>)
        .call(empty::<ListFindings>)
        .call(no_finding)
        .call(unshared::<ShareSession>)
        .call(unshared::<UnshareSession>)
        .call(unshared::<GetShare>)
        .call(unshared::<CopyShare>)
        .call(no_login::<StartLogin>)
        .call(no_login::<CompleteLogin>)
        .call(empty::<ListGroups>)
        .call(empty::<ListGroupReminders>)
        .call(empty::<GetGroupImages>)
        .call(ungrouped::<CreateGroup>)
        .call(ungrouped::<GetGroup>)
        .call(ungrouped::<SendToGroup>)
        .call(ungrouped::<GroupInvite>)
        .call(ungrouped::<PeekGroup>)
        .call(ungrouped::<JoinGroup>)
        .call(ungrouped::<LeaveGroup>)
        .call(ungrouped::<PinGroup>)
        .call(ungrouped::<ShareGroupApps>)
        .call(ungrouped::<AnswerGroupApproval>)
        .call(ungrouped::<DeleteGroupReminder>)
        .stream(watch_project)
        .call(add_machine_over_ssh)
        .call(get_node_token)
        .call(revoke_node_token)
        .call(cancel_work)
        .call(get_codex_login)
        .duplex(attach_terminal)
}

async fn no_finding(_: Cx, _: UpdateFinding) -> Reply<Finding> {
    asked::<UpdateFinding>();
    Err(ApiError::NotFound {})
}

pub(super) fn refused<T>() -> Reply<T> {
    Err(ApiError::bad_request(
        "Machines are reached through a desktop now.",
    ))
}

/// Logs a retired request by name, to show which ones an app still sends.
fn asked<R>() {
    log::debug!("retired request: {}", std::any::type_name::<R>());
}

async fn machine<R: Call>(_: Cx, _: R) -> Reply<R::Reply> {
    asked::<R>();
    refused()
}

/// Refuses what this server no longer does: it runs the assistant only.
async fn gone<R: Call>(_: Cx, _: R) -> Reply<R::Reply> {
    asked::<R>();
    Err(ApiError::bad_request(
        "This server runs the assistant only: projects, research and coding agents are not available.",
    ))
}

/// Refuses website sign-in: every server has one owner, whose devices join with a code.
async fn no_login<R: Call>(_: Cx, _: R) -> Reply<R::Reply> {
    asked::<R>();
    Err(no_website_sign_in())
}

/// Why website sign-in fails, for signed-in keys and guests alike.
pub(crate) fn no_website_sign_in() -> ApiError {
    ApiError::bad_request(
        "Website sign-in is not available: this server has one owner. Link this device from \
         the owner's phone or Mac with a code.",
    )
}

/// Refuses sharing a chat, opening a shared one and copying it.
async fn unshared<R: Call>(_: Cx, _: R) -> Reply<R::Reply> {
    asked::<R>();
    Err(ApiError::bad_request("Sharing was removed."))
}

/// Refuses everything a group chat did but listing: there are no groups.
async fn ungrouped<R: Call>(_: Cx, _: R) -> Reply<R::Reply> {
    asked::<R>();
    Err(ApiError::bad_request("Group chats were removed."))
}

async fn empty<R: Call>(_: Cx, _: R) -> Reply<R::Reply>
where
    R::Reply: Default,
{
    asked::<R>();
    Ok(R::Reply::default())
}

/// Adding a machine over ssh was removed; released apps still ask.
async fn add_machine_over_ssh(_: Cx, _: AddMachineOverSsh) -> Reply<SshAdd> {
    Ok(SshAdd {
        machine_id: None,
        system: String::new(),
        error: "Adding a machine over SSH was removed. Add machines from a desktop.".into(),
        output: Vec::new(),
    })
}

/// No token is claimed any more.
async fn get_node_token(_: Cx, _: GetNodeToken) -> Reply<Option<String>> {
    Err(ApiError::NotFound {})
}

/// No token can be claimed, so there is nothing to revoke.
async fn revoke_node_token(_: Cx, _: RevokeNodeToken) -> Reply<()> {
    Ok(())
}

async fn cancel_work(_: Cx, _: CancelWork) -> Reply<bool> {
    Err(ApiError::NotFound {})
}

async fn get_codex_login(_: Cx, _: GetCodexLogin) -> Reply<CodexLoginState> {
    Ok(CodexLoginState::Gone {})
}

/// Ends at once: there are no projects to watch.
async fn watch_project(_: Cx, _: WatchProject, _: Sink<ProjectChange>) -> Reply<()> {
    Ok(())
}

/// Ends at once: the terminal's machine is out of the server's reach.
async fn attach_terminal(
    _: Cx,
    _: AttachTerminal,
    _: Uplink<TerminalInput>,
    sink: Sink<TerminalEvent>,
) -> Reply<()> {
    sink.send(&TerminalEvent::Ended {
        state: TerminalState::Offline {},
    })
    .await?;
    Ok(())
}
