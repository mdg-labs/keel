//! A batch that creates a project and items under it, then changes a workflow, sees those items
//! as it sees the ones the document already holds.
//!
//! Every test works in temporary directories it creates and removes. The workspace the batch
//! runs in and the one that learns the new project's ID are made by the same steps with the
//! same seeds, so the project gets the same ID in both.

mod common;

mod review_batch_projects {
    use keel_core::{Command, NodeKind, StatusCategory, StatusId, Workflow};

    use crate::common::{
        TempDir, author, create, create_item, create_project, get_item, list_workflows, project_id,
    };

    fn status_id(workflow: &Workflow, category: StatusCategory) -> StatusId {
        workflow
            .live_statuses()
            .into_iter()
            .find(|status| status.category == category)
            .unwrap()
            .id
    }

    #[test]
    fn a_workflow_change_moves_the_items_of_a_project_created_in_the_same_batch() {
        let tmp = TempDir::new();
        let mut learner = create(&tmp.path("learner"));
        let mut core = create(&tmp.path("ws"));
        learner
            .execute(&author(1), create_project("Fresh", "FRESH"))
            .unwrap();
        let fresh = project_id(&learner, "FRESH");

        let workflow = list_workflows(&core, false).remove(0);
        let todo = status_id(&workflow, StatusCategory::Todo);
        let doing = status_id(&workflow, StatusCategory::InProgress);
        let mut task = create_item(NodeKind::Task, fresh, "Fresh task");
        if let Command::CreateItem { status, .. } = &mut task {
            *status = Some(doing);
        }
        core.execute(
            &author(1),
            Command::Batch {
                commands: vec![
                    create_project("Fresh", "FRESH"),
                    task,
                    Command::DeleteStatus {
                        status: doing,
                        move_items_to: todo,
                    },
                ],
            },
        )
        .unwrap();

        let task = crate::common::children(&core, fresh, false).remove(0);
        let held = get_item(&core, task.id, false).unwrap().node.status;
        assert_eq!(held, Some(todo));
    }
}
