//! Task Runner Example - Advanced Level
//!
//! A complete task management system demonstrating:
//! - Complex state management with Vec<Task>
//! - Priority levels (Low, Medium, High)
//! - Custom validation
//! - Advanced statistics
//! - Business logic implementation
//! - A repeatable option with sub-parameters (`add --notify`), one of them
//!   marked `secure: true` and kept out of the REPL history
//! - Global options read by every handler: `--quiet` / `-q` silences the
//!   confirmations, `--style` picks the priority markers of `list`
//!   (`emoji`, the default, or `ascii`)
//!
//! # Usage
//!
//! ```bash
//! # REPL mode
//! cargo run --example task_runner
//!
//! # REPL mode, every line using the ASCII markers
//! cargo run --example task_runner -- --style ascii
//!
//! # CLI mode
//! cargo run --example task_runner -- add "Write documentation" --priority high
//! cargo run --example task_runner -- add "Ship" --notify email to=me@example.org
//! cargo run --example task_runner -- list
//! cargo run --example task_runner -- complete 1
//! cargo run --example task_runner -- -q add "Quiet task"
//! cargo run --example task_runner -- --style ascii add "Ship" list
//! ```

use dynamic_cli::context::downcast_mut;
use dynamic_cli::prelude::*;
use dynamic_cli::utils::{is_blank, parse_int};

// ============================================================================
// DOMAIN MODEL
// ============================================================================

/// Task priority levels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Priority {
    Low,
    Medium,
    High,
}

impl Priority {
    /// Parse priority from string
    fn from_str(s: &str) -> Result<Self> {
        match s.to_lowercase().as_str() {
            "low" | "l" => Ok(Priority::Low),
            "medium" | "med" | "m" => Ok(Priority::Medium),
            "high" | "hi" | "h" => Ok(Priority::High),
            _ => Err(DynamicCliError::Validation(
                dynamic_cli::error::ValidationError::CustomConstraint {
                    arg_name: "priority".to_string(),
                    reason: format!("Invalid priority '{}'. Must be: low, medium, or high", s),
                    suggestion: None,
                },
            )),
        }
    }

    /// Get priority as display string
    fn as_str(&self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::Medium => "Medium",
            Priority::High => "High",
        }
    }
}

/// A task in the system
#[derive(Debug, Clone)]
struct Task {
    id: usize,
    description: String,
    priority: Priority,
    completed: bool,
    /// Who to notify on completion, one entry per `--notify` occurrence
    notifications: Vec<String>,
}

impl Task {
    /// Create a new task
    fn new(id: usize, description: String, priority: Priority, notifications: Vec<String>) -> Self {
        Self {
            id,
            description,
            priority,
            completed: false,
            notifications,
        }
    }

    /// Format task for display, with emoji or ASCII priority markers
    fn format(&self, ascii: bool) -> String {
        let status = if self.completed { "✓" } else { " " };
        let priority = match (self.priority, ascii) {
            (Priority::High, false) => "🔴",
            (Priority::Medium, false) => "🟡",
            (Priority::Low, false) => "🟢",
            (Priority::High, true) => "[H]",
            (Priority::Medium, true) => "[M]",
            (Priority::Low, true) => "[L]",
        };
        format!(
            "[{}] {} {} - {}",
            status,
            priority,
            self.description,
            self.priority.as_str()
        )
    }
}

// ============================================================================
// CONTEXT
// ============================================================================

/// Execution context for task runner
#[derive(Default)]
struct TaskRunnerContext {
    tasks: Vec<Task>,
    next_id: usize,
    total_completed: usize,
}

impl TaskRunnerContext {
    /// Add a new task
    fn add_task(
        &mut self,
        description: String,
        priority: Priority,
        notifications: Vec<String>,
    ) -> usize {
        let id = self.next_id;
        self.next_id += 1;

        let task = Task::new(id, description, priority, notifications);
        self.tasks.push(task);

        id
    }

    /// Find task by ID
    fn find_task_mut(&mut self, id: usize) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// Get pending tasks (not completed)
    fn pending_tasks(&self) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| !t.completed)
            .cloned()
            .collect()
    }

    /// Get all tasks
    fn all_tasks(&self) -> Vec<Task> {
        self.tasks.clone()
    }

    /// Complete a task by ID
    fn complete_task(&mut self, id: usize) -> Result<()> {
        let task = self.find_task_mut(id).ok_or_else(|| {
            DynamicCliError::Validation(dynamic_cli::error::ValidationError::CustomConstraint {
                arg_name: "id".to_string(),
                reason: format!("Task with ID {} not found", id),
                suggestion: None,
            })
        })?;

        if task.completed {
            return Err(DynamicCliError::Validation(
                dynamic_cli::error::ValidationError::CustomConstraint {
                    arg_name: "id".to_string(),
                    reason: format!("Task {} is already completed", id),
                    suggestion: None,
                },
            ));
        }

        task.completed = true;
        self.total_completed += 1;

        Ok(())
    }

    /// Delete a task by ID
    fn delete_task(&mut self, id: usize) -> Result<String> {
        let index = self.tasks.iter().position(|t| t.id == id).ok_or_else(|| {
            DynamicCliError::Validation(dynamic_cli::error::ValidationError::CustomConstraint {
                arg_name: "id".to_string(),
                reason: format!("Task with ID {} not found", id),
                suggestion: None,
            })
        })?;

        let task = self.tasks.remove(index);
        Ok(task.description)
    }

    /// Remove all completed tasks
    fn clear_completed(&mut self) -> usize {
        let initial_len = self.tasks.len();
        self.tasks.retain(|t| !t.completed);
        initial_len - self.tasks.len()
    }

    /// Calculate statistics
    fn calculate_stats(&self) -> TaskStats {
        let total = self.tasks.len();
        let completed = self.tasks.iter().filter(|t| t.completed).count();
        let pending = total - completed;

        let high_priority = self
            .tasks
            .iter()
            .filter(|t| !t.completed && t.priority == Priority::High)
            .count();

        let completion_rate = if total > 0 {
            (completed as f64 / total as f64) * 100.0
        } else {
            0.0
        };

        TaskStats {
            total,
            completed,
            pending,
            high_priority,
            completion_rate,
            total_completed_ever: self.total_completed,
        }
    }
}

impl ExecutionContext for TaskRunnerContext {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Statistics about tasks
struct TaskStats {
    total: usize,
    completed: usize,
    pending: usize,
    high_priority: usize,
    completion_rate: f64,
    total_completed_ever: usize,
}

// ============================================================================
// GLOBAL OPTIONS
// ============================================================================

/// `--quiet` given on the line, or when the REPL was launched
fn is_quiet(args: &ParsedArgs) -> bool {
    args.get_global("quiet") == Some("true")
}

/// `--style ascii` given; `emoji` is the default of the configuration
fn ascii_markers(args: &ParsedArgs) -> bool {
    args.get_global("style") == Some("ascii")
}

// ============================================================================
// COMMAND HANDLERS
// ============================================================================

/// Add a new task
struct AddCommand;

impl CommandHandler for AddCommand {
    fn execute(&self, context: &mut dyn ExecutionContext, args: &ParsedArgs) -> Result<()> {
        let ctx = downcast_mut::<TaskRunnerContext>(context).ok_or_else(|| {
            DynamicCliError::Execution(dynamic_cli::error::ExecutionError::ContextDowncastFailed {
                expected_type: "TaskRunnerContext".to_string(),
                suggestion: None,
            })
        })?;

        // Get and validate description
        let description = args.get_scalar("description").ok_or_else(|| {
            DynamicCliError::Parse(dynamic_cli::error::ParseError::MissingArgument {
                argument: "description".to_string(),
                command: "add".to_string(),
                suggestion: None,
            })
        })?;

        if is_blank(description) {
            return Err(DynamicCliError::Validation(
                dynamic_cli::error::ValidationError::CustomConstraint {
                    arg_name: "description".to_string(),
                    reason: "Description cannot be empty".to_string(),
                    suggestion: None,
                },
            ));
        }

        // Parse priority
        let priority_str = args.get_scalar("priority").unwrap_or("medium");
        let priority = Priority::from_str(priority_str)?;

        // Collect notifications: one occurrence per `--notify`, in the
        // order typed. The webhook token is never displayed.
        let notifications: Vec<String> = args
            .get_repeated("notify")
            .unwrap_or_default()
            .iter()
            .map(|occurrence| match occurrence.discriminant.as_str() {
                "email" => format!("email {}", occurrence.params["to"]),
                _ => {
                    let token = if occurrence.params.contains_key("token") {
                        " (with token)"
                    } else {
                        ""
                    };
                    format!("webhook {}{}", occurrence.params["url"], token)
                }
            })
            .collect();

        // Add task
        let id = ctx.add_task(description.to_string(), priority, notifications.clone());

        if is_quiet(args) {
            return Ok(());
        }
        println!("✓ Task added with ID {}: {}", id, description);
        println!("  Priority: {}", priority.as_str());
        for notification in &notifications {
            println!("  Notify:   {}", notification);
        }

        Ok(())
    }
}

/// List tasks
struct ListCommand;

impl CommandHandler for ListCommand {
    fn execute(&self, context: &mut dyn ExecutionContext, args: &ParsedArgs) -> Result<()> {
        let ctx = downcast_mut::<TaskRunnerContext>(context).ok_or_else(|| {
            DynamicCliError::Execution(dynamic_cli::error::ExecutionError::ContextDowncastFailed {
                expected_type: "TaskRunnerContext".to_string(),
                suggestion: None,
            })
        })?;

        // Check if --all flag is present
        let show_all = args.get_scalar("all").map(|v| v == "true").unwrap_or(false);

        let tasks = if show_all {
            ctx.all_tasks()
        } else {
            ctx.pending_tasks()
        };

        if tasks.is_empty() {
            if show_all {
                println!("No tasks yet. Use 'add' to create one.");
            } else {
                println!("No pending tasks! Use 'add' to create one, or 'list --all' to see completed tasks.");
            }
            return Ok(());
        }

        if show_all {
            println!("\nAll Tasks ({}):", tasks.len());
        } else {
            println!("\nPending Tasks ({}):", tasks.len());
        }
        println!("{}", "=".repeat(60));

        let ascii = ascii_markers(args);
        for task in &tasks {
            println!("  [{}] {}", task.id, task.format(ascii));
            for notification in &task.notifications {
                println!("        notify: {}", notification);
            }
        }

        println!();

        Ok(())
    }
}

/// Mark a task as completed
struct CompleteCommand;

impl CommandHandler for CompleteCommand {
    fn execute(&self, context: &mut dyn ExecutionContext, args: &ParsedArgs) -> Result<()> {
        let ctx = downcast_mut::<TaskRunnerContext>(context).ok_or_else(|| {
            DynamicCliError::Execution(dynamic_cli::error::ExecutionError::ContextDowncastFailed {
                expected_type: "TaskRunnerContext".to_string(),
                suggestion: None,
            })
        })?;

        let id_str = args.get_scalar("id").ok_or_else(|| {
            DynamicCliError::Parse(dynamic_cli::error::ParseError::MissingArgument {
                argument: "id".to_string(),
                command: "complete".to_string(),
                suggestion: None,
            })
        })?;
        let id = parse_int(id_str, "id")? as usize;

        let description = ctx
            .tasks
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.description.clone())
            .ok_or_else(|| {
                DynamicCliError::Validation(dynamic_cli::error::ValidationError::CustomConstraint {
                    arg_name: "id".to_string(),
                    reason: format!("Task with ID {} not found", id),
                    suggestion: None,
                })
            })?;

        ctx.complete_task(id)?;

        if !is_quiet(args) {
            println!("✓ Task {} completed: {}", id, description);
        }

        Ok(())
    }
}

/// Delete a task
struct DeleteCommand;

impl CommandHandler for DeleteCommand {
    fn execute(&self, context: &mut dyn ExecutionContext, args: &ParsedArgs) -> Result<()> {
        let ctx = downcast_mut::<TaskRunnerContext>(context).ok_or_else(|| {
            DynamicCliError::Execution(dynamic_cli::error::ExecutionError::ContextDowncastFailed {
                expected_type: "TaskRunnerContext".to_string(),
                suggestion: None,
            })
        })?;

        let id_str = args.get_scalar("id").ok_or_else(|| {
            DynamicCliError::Parse(dynamic_cli::error::ParseError::MissingArgument {
                argument: "id".to_string(),
                command: "delete".to_string(),
                suggestion: None,
            })
        })?;
        let id = parse_int(id_str, "id")? as usize;

        let description = ctx.delete_task(id)?;

        if !is_quiet(args) {
            println!("✓ Task {} deleted: {}", id, description);
        }

        Ok(())
    }
}

/// Clear all completed tasks
struct ClearCommand;

impl CommandHandler for ClearCommand {
    fn execute(&self, context: &mut dyn ExecutionContext, args: &ParsedArgs) -> Result<()> {
        let ctx = downcast_mut::<TaskRunnerContext>(context).ok_or_else(|| {
            DynamicCliError::Execution(dynamic_cli::error::ExecutionError::ContextDowncastFailed {
                expected_type: "TaskRunnerContext".to_string(),
                suggestion: None,
            })
        })?;

        let count = ctx.clear_completed();

        if is_quiet(args) {
            return Ok(());
        }
        if count == 0 {
            println!("No completed tasks to clear.");
        } else {
            println!("✓ Cleared {} completed task(s).", count);
        }

        Ok(())
    }
}

/// Show task statistics
struct StatsCommand;

impl CommandHandler for StatsCommand {
    fn execute(&self, context: &mut dyn ExecutionContext, _args: &ParsedArgs) -> Result<()> {
        let ctx = downcast_mut::<TaskRunnerContext>(context).ok_or_else(|| {
            DynamicCliError::Execution(dynamic_cli::error::ExecutionError::ContextDowncastFailed {
                expected_type: "TaskRunnerContext".to_string(),
                suggestion: None,
            })
        })?;

        let stats = ctx.calculate_stats();

        println!("\n📊 Task Statistics");
        println!("{}", "=".repeat(40));
        println!("  Total tasks:       {}", stats.total);
        println!("  Completed:         {}", stats.completed);
        println!("  Pending:           {}", stats.pending);
        println!("  High priority:     {}", stats.high_priority);
        println!("  Completion rate:   {:.1}%", stats.completion_rate);
        println!("  Total completed:   {}", stats.total_completed_ever);
        println!();

        Ok(())
    }
}

// ============================================================================
// MAIN
// ============================================================================

fn main() -> Result<()> {
    CliBuilder::new()
        .config_file("examples/configs/task_runner.yaml")
        .context(Box::new(TaskRunnerContext::default()))
        .register_sync_handler("add_handler", Box::new(AddCommand))
        .register_sync_handler("list_handler", Box::new(ListCommand))
        .register_sync_handler("complete_handler", Box::new(CompleteCommand))
        .register_sync_handler("delete_handler", Box::new(DeleteCommand))
        .register_sync_handler("clear_handler", Box::new(ClearCommand))
        .register_sync_handler("stats_handler", Box::new(StatsCommand))
        .build()?
        .run()
}
