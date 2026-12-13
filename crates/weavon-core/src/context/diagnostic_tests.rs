use super::Context;
use crate::{Diagnostic, NodePath};

#[test]
fn a_node_diagnostic_keeps_its_node_until_the_diagnostic_is_removed() {
    let mut context = Context::pure();
    let first = NodePath::from_indices([0, 2]);
    let second = NodePath::from_indices([1, 0]);
    context.emit_diagnostic(Diagnostic::warning("a", "m"));
    context.emit_node_diagnostic(Diagnostic::warning("b", "m"), first.clone());
    context.emit_node_diagnostic(Diagnostic::warning("c", "m"), second);
    assert_eq!(context.diagnostic_node(0), None);
    assert_eq!(context.diagnostic_node(1), Some(&first));

    context.truncate_diagnostics(2);
    context.emit_diagnostic(Diagnostic::warning("d", "m"));
    assert_eq!(context.diagnostics().len(), 3);
    assert_eq!(context.diagnostic_node(1), Some(&first));
    assert_eq!(context.diagnostic_node(2), None);

    context.clear_diagnostics();
    context.emit_diagnostic(Diagnostic::warning("e", "m"));
    context.emit_diagnostic(Diagnostic::warning("f", "m"));
    assert_eq!(context.diagnostic_node(1), None);
}
