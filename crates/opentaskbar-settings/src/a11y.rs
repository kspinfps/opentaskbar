//! Accessibility glue for Settings controls.
//!
//! Settings rows render their title next to a control that is built before the
//! row exists, so the control cannot be handed its accessible name directly.
//! [`NameScope`] solves this like an HTML `<label>` wrapping its control: the row
//! publishes its title while its control subtree requests layout, and
//! [`Labelled`] controls build themselves at that moment and adopt the title as
//! their UI Automation name.
//!
//! Both elements are layout transparent: they return the child's layout node,
//! paint only the child and carry explicit element ids so they never consume the
//! frame's generated-id counter. Nothing here runs outside the normal draw pass,
//! so an idle window with no automation client pays only for the nodes that the
//! PlainUI controls already register.

use std::cell::RefCell;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, FocusHandle, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, SharedString, Window,
};

thread_local! {
    static NAME_SCOPE: RefCell<Vec<SharedString>> = const { RefCell::new(Vec::new()) };
}

/// The accessible name published by the innermost enclosing [`NameScope`] that
/// is currently requesting layout, if any.
pub(crate) fn scoped_name() -> Option<SharedString> {
    NAME_SCOPE.with(|stack| stack.borrow().last().cloned())
}

/// Publishes `name` to [`Labelled`] controls inside `child`.
pub(crate) struct NameScope {
    name: SharedString,
    child: AnyElement,
}

/// Wraps a row control so labelled controls inside it are named after the row.
pub(crate) fn name_scope(name: SharedString, child: impl IntoElement) -> NameScope {
    NameScope {
        name,
        child: child.into_any_element(),
    }
}

impl Element for NameScope {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name(SharedString::new_static("a11y-name-scope")))
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        NAME_SCOPE.with(|stack| stack.borrow_mut().push(self.name.clone()));
        let layout = self.child.request_layout(window, cx);
        NAME_SCOPE.with(|stack| {
            stack.borrow_mut().pop();
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// How a [`Labelled`] control is built once its row name is known. Builders are
/// stored by value (no boxing), so wrapping a control costs no heap allocation
/// beyond the closure captures the control itself needs.
pub(crate) trait BuildControl: 'static {
    /// Whether the builder receives a focus handle kept in element state.
    const TRACKS_FOCUS: bool;

    fn build(
        self,
        name: Option<SharedString>,
        focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

/// Builder of [`labelled`].
pub(crate) struct Named<F>(F);

impl<F> BuildControl for Named<F>
where
    F: FnOnce(Option<SharedString>, &mut Window, &mut App) -> AnyElement + 'static,
{
    const TRACKS_FOCUS: bool = false;

    fn build(
        self,
        name: Option<SharedString>,
        _focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        (self.0)(name, window, cx)
    }
}

/// Builder of [`focus_tracked`].
pub(crate) struct Focused<F>(F);

impl<F> BuildControl for Focused<F>
where
    F: FnOnce(Option<SharedString>, FocusHandle, &mut Window, &mut App) -> AnyElement + 'static,
{
    const TRACKS_FOCUS: bool = true;

    fn build(
        self,
        name: Option<SharedString>,
        focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let focus = focus.unwrap_or_else(|| cx.focus_handle().tab_stop(true));
        (self.0)(name, focus, window, cx)
    }
}

/// A control built lazily while it requests layout, so it can read the name of
/// its enclosing [`NameScope`] and, for [`focus_tracked`], a focus handle that
/// persists across frames.
///
/// The wrapper reuses the control's own element id: the control becomes its
/// only child, so the id stays unique among siblings and no id is allocated.
pub(crate) struct Labelled<B> {
    id: ElementId,
    build: Option<B>,
}

/// Builds the control with the enclosing row's name (if any).
pub(crate) fn labelled<F>(control_id: ElementId, build: F) -> Labelled<Named<F>>
where
    F: FnOnce(Option<SharedString>, &mut Window, &mut App) -> AnyElement + 'static,
{
    Labelled {
        id: control_id,
        build: Some(Named(build)),
    }
}

/// Builds the control with the enclosing row's name (if any) and a focus handle
/// kept in this element's state. Controls whose own focus handle is internal
/// pass this handle instead, so the accessibility node can report keyboard
/// focus. The handle is a plain tab stop at index 0, exactly what an internal
/// `focusable()` handle is.
pub(crate) fn focus_tracked<F>(control_id: ElementId, build: F) -> Labelled<Focused<F>>
where
    F: FnOnce(Option<SharedString>, FocusHandle, &mut Window, &mut App) -> AnyElement + 'static,
{
    Labelled {
        id: control_id,
        build: Some(Focused(build)),
    }
}

impl<B: BuildControl> Element for Labelled<B> {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = match self.build.take() {
            Some(build) => {
                let focus = match id {
                    Some(id) if B::TRACKS_FOCUS => Some(window.with_element_state(
                        id,
                        |state: Option<FocusHandle>, _| {
                            let handle = state.unwrap_or_else(|| cx.focus_handle().tab_stop(true));
                            (handle.clone(), handle)
                        },
                    )),
                    _ => None,
                };
                build.build(scoped_name(), focus, window, cx)
            }
            None => gpui::Empty.into_any_element(),
        };
        let layout = child.request_layout(window, cx);
        (layout, child)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
    }
}

/// Exposes a pointer-only element (a painted caption or clear button) as a
/// named UI Automation button whose Invoke runs `invoke`.
pub(crate) fn invoke_button(
    element: impl IntoElement,
    name: impl Into<SharedString>,
    invoke: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    use plainui::accessibility::{AccessibilityInfo, SemanticRole, wrap_accessible_with_actions};
    use plainui::semantic_actions::{ActionError, SemanticAction};
    let mut info = AccessibilityInfo::for_role(SemanticRole::Button);
    info.name = Some(name.into());
    wrap_accessible_with_actions(
        element.into_any_element(),
        info,
        None,
        std::rc::Rc::new(move |action, _, window, cx| {
            if action != SemanticAction::Invoke {
                return Err(ActionError::Unsupported);
            }
            invoke(window, cx);
            Ok(())
        }),
    )
}

impl crate::SettingsView {
    /// Applies a text edit to `field` exactly as typing does: the shared
    /// replace path plus, for the search field, opening or closing the search
    /// overlay when the query becomes non-empty or empty.
    pub(crate) fn apply_text_edit(
        &mut self,
        field: crate::ActiveTextField,
        range: std::ops::Range<usize>,
        text: &str,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::ActiveTextField;
        use opentaskbar_ui::settings_search::SettingsPage;
        let was_non_empty = field == ActiveTextField::Search && !self.search_text.is_empty();
        // replace_text_field_range clears the marked range (commit/cancel).
        self.replace_text_field_range(field, range, text);
        if field == ActiveTextField::Search {
            if !self.search_text.is_empty()
                && !self.search_transition.active
                && !matches!(self.page, SettingsPage::Widgets | SettingsPage::Themes)
            {
                self.activate_search(window, cx);
                return;
            }
            if was_non_empty && self.search_text.is_empty() && self.search_transition.active {
                self.dismiss_search(window, cx);
                return;
            }
        }
        cx.notify();
    }

    /// Exposes a custom single-line text field as an edit control named `name`
    /// whose value is the field's text (bullets for secrets) and whose
    /// Value.SetValue replaces the whole text through [`Self::apply_text_edit`].
    pub(crate) fn accessible_text_field(
        &self,
        element: impl IntoElement,
        field: crate::ActiveTextField,
        name: impl Into<SharedString>,
        focus: FocusHandle,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let (mut info, handler) = self.text_field_semantics(field, cx);
        info.name = Some(name.into());
        plainui::accessibility::wrap_accessible_with_actions(
            element.into_any_element(),
            info,
            Some(focus),
            handler,
        )
    }

    /// Unnamed edit-control semantics for `field`: its text (bullets for
    /// secrets) as the value, and a SetText handler that replaces the whole
    /// text through [`Self::apply_text_edit`].
    pub(crate) fn text_field_semantics(
        &self,
        field: crate::ActiveTextField,
        cx: &mut gpui::Context<Self>,
    ) -> (
        plainui::accessibility::AccessibilityInfo,
        plainui::semantic_actions::SemanticActionHandler,
    ) {
        use plainui::accessibility::{AccessibilityInfo, SemanticRole};
        use plainui::semantic_actions::{ActionError, SemanticAction};
        let (text, _) = self.text_field_ref(field);
        let value: SharedString = if field.is_secret() {
            "\u{2022}".repeat(text.chars().count()).into()
        } else {
            SharedString::from(text.to_owned())
        };
        let mut info = AccessibilityInfo::for_role(SemanticRole::TextInput);
        info.value_text = Some(value.clone());
        info.text_value = Some(value);
        let entity = cx.entity().downgrade();
        let handler: plainui::semantic_actions::SemanticActionHandler =
            std::rc::Rc::new(move |action, _, window, app| {
                let SemanticAction::SetText(text) = action else {
                    return Err(ActionError::Unsupported);
                };
                entity
                    .update(app, |this, cx| {
                        let len = this.text_field_ref(field).0.encode_utf16().count();
                        this.apply_text_edit(field, 0..len, &text, window, cx);
                    })
                    .map_err(|_| ActionError::NotRegistered)
            });
        (info, handler)
    }
}

impl crate::SettingsView {
    /// The search field's clear button: leaves an active search overlay, or
    /// empties the query and keeps typing focus in the field.
    pub(crate) fn clear_search_from_button(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.search_transition.active {
            self.dismiss_search(window, cx);
        } else {
            self.clear_search();
            self.highlight_row = None;
            self.scroll_anchor = None;
            self.search_focus.focus(window, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Entity, TestAppContext, VisualTestContext, px};
    use opentaskbar_core::i18n as loc;
    use opentaskbar_core::settings::DockSettings;
    use plainui::accessibility::{
        AccessibilityNode, AriaCurrent, SemanticRole, accessibility_tree,
    };
    use plainui::semantic_actions::{SemanticAction, dispatch_to_path};

    use crate::SettingsView;

    fn open(cx: &mut TestAppContext) -> (Entity<SettingsView>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|window, cx| {
            SettingsView::new_with_recovery(
                DockSettings::default(),
                None,
                gpui::size(px(1180.0), px(860.0)),
                window,
                cx,
            )
        });
        cx.run_until_parked();
        (view, cx)
    }

    fn redraw(cx: &mut VisualTestContext) {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }

    fn tree(cx: &mut VisualTestContext) -> Vec<AccessibilityNode> {
        cx.update(|window, _| accessibility_tree(window.window_handle().window_id()))
    }

    fn named(nodes: &[AccessibilityNode], role: SemanticRole, name: &str) -> AccessibilityNode {
        nodes
            .iter()
            .find(|node| node.info.role == role && node.info.name.as_deref() == Some(name))
            .cloned()
            .unwrap_or_else(|| panic!("no {role:?} node named {name:?}"))
    }

    fn dispatch(cx: &mut VisualTestContext, node: &AccessibilityNode, action: SemanticAction) {
        let path = node.path.clone();
        cx.update(|window, app| dispatch_to_path(window, app, &path, action))
            .expect("semantic action dispatch");
        redraw(cx);
    }

    fn by_path(nodes: &[AccessibilityNode], node: &AccessibilityNode) -> AccessibilityNode {
        nodes
            .iter()
            .find(|candidate| candidate.path == node.path)
            .cloned()
            .expect("node is still registered")
    }

    #[gpui::test]
    fn settings_controls_expose_roles_names_and_values(cx: &mut TestAppContext) {
        let _window_guard = crate::window_chrome::settings_view_test_guard();
        let (_view, cx) = open(cx);
        let nodes = tree(cx);

        let switches: Vec<_> = nodes
            .iter()
            .filter(|node| node.info.role == SemanticRole::Switch)
            .collect();
        assert!(switches.len() > 3, "Dock page renders its switches");
        for switch in &switches {
            assert!(
                switch
                    .info
                    .name
                    .as_ref()
                    .is_some_and(|name| !name.is_empty()),
                "every switch is named after its row: {:?}",
                switch.path
            );
            assert!(switch.focusable, "switches are keyboard focusable");
            assert!(switch.info.checked.is_some(), "switches report a state");
        }
        named(&nodes, SemanticRole::Switch, &loc::t("PreviewsEnabled"));

        let combo = named(&nodes, SemanticRole::ComboBox, &loc::t("DockSize"));
        assert_eq!(combo.info.expanded, Some(false));
        assert!(combo.focusable);
        assert!(
            combo
                .info
                .value_text
                .as_ref()
                .is_some_and(|value| !value.is_empty()),
            "a dropdown reports its selection as its value"
        );

        let sliders: Vec<_> = nodes
            .iter()
            .filter(|node| node.info.role == SemanticRole::Slider)
            .collect();
        assert!(!sliders.is_empty(), "Dock page renders sliders or steppers");
        for slider in &sliders {
            assert!(
                slider.info.name.is_some(),
                "slider named: {:?}",
                slider.path
            );
            assert!(slider.info.value_text.is_some(), "slider value text");
            assert!(slider.info.value_now.is_some() && slider.info.value_max.is_some());
        }

        let search = named(
            &nodes,
            SemanticRole::TextInput,
            &loc::t("SettingsSearchPlaceholder"),
        );
        assert!(search.focusable);
        assert_eq!(search.info.value_text.as_deref(), Some(""));

        named(&nodes, SemanticRole::Button, &loc::t("Minimize"));
        named(&nodes, SemanticRole::Button, &loc::t("Close"));

        let current: Vec<_> = nodes
            .iter()
            .filter(|node| node.info.current == Some(AriaCurrent::Page))
            .collect();
        assert_eq!(current.len(), 1, "exactly the active page is current");
        assert_eq!(
            current[0].info.name.as_deref(),
            Some(
                opentaskbar_ui::settings_search::SettingsPage::Dock
                    .title()
                    .as_str()
            )
        );

        crate::window_chrome::reset_window_change_signal();
    }

    #[gpui::test]
    fn semantic_actions_drive_settings_controls(cx: &mut TestAppContext) {
        let _window_guard = crate::window_chrome::settings_view_test_guard();
        let (view, cx) = open(cx);

        // Toggle pattern on a row switch flips the setting and its node.
        let nodes = tree(cx);
        let switch = named(&nodes, SemanticRole::Switch, &loc::t("PreviewsEnabled"));
        let before = cx.update(|_, app| view.read(app).settings.previews_enabled);
        assert_eq!(switch.info.checked, Some(before));
        dispatch(cx, &switch, SemanticAction::Toggle);
        assert_eq!(
            cx.update(|_, app| view.read(app).settings.previews_enabled),
            !before
        );
        assert_eq!(by_path(&tree(cx), &switch).info.checked, Some(!before));

        // Expand opens the dropdown; its options are named list items.
        let combo = named(&tree(cx), SemanticRole::ComboBox, &loc::t("DockSize"));
        dispatch(cx, &combo, SemanticAction::Expand);
        assert!(cx.update(|_, app| view.read(app).open_dropdown.is_some()));
        let nodes = tree(cx);
        assert_eq!(by_path(&nodes, &combo).info.expanded, Some(true));
        let options: Vec<_> = nodes
            .iter()
            .filter(|node| node.info.role == SemanticRole::ListItem)
            .collect();
        assert!(options.len() > 1, "open dropdown lists its options");
        assert!(
            options
                .iter()
                .all(|node| node.info.name.as_ref().is_some_and(|name| !name.is_empty())),
            "dropdown options are named"
        );
        dispatch(cx, &combo, SemanticAction::Collapse);
        assert!(cx.update(|_, app| view.read(app).open_dropdown.is_none()));

        // Focus moves keyboard focus and the node reports it; SetValue types.
        let search = named(
            &tree(cx),
            SemanticRole::TextInput,
            &loc::t("SettingsSearchPlaceholder"),
        );
        dispatch(cx, &search, SemanticAction::Focus);
        assert!(cx.update(|window, app| view.read(app).search_focus.is_focused(window)));
        // PlainUI paths carry a per-frame generated segment, so a re-rendered
        // field may register under a new path; match by role and name.
        let search_name = loc::t("SettingsSearchPlaceholder");
        let focused = tree(cx)
            .into_iter()
            .find(|node| {
                node.info.role == SemanticRole::TextInput
                    && node.info.name.as_deref() == Some(search_name.as_str())
                    && node.focused
            })
            .expect("the focused search field reports keyboard focus");
        dispatch(cx, &focused, SemanticAction::SetText("scale".into()));
        assert_eq!(
            cx.update(|_, app| view.read(app).search_text.clone()),
            "scale"
        );

        crate::window_chrome::reset_window_change_signal();
    }

    /// The node whose element path carries `id` (paths shift between frames,
    /// the explicit ids inside them do not).
    fn with_id(nodes: &[AccessibilityNode], role: SemanticRole, id: &str) -> AccessibilityNode {
        nodes
            .iter()
            .find(|node| {
                node.info.role == role && node.path.iter().any(|seg| seg.to_string().contains(id))
            })
            .cloned()
            .unwrap_or_else(|| panic!("no {role:?} node under {id:?}"))
    }

    #[gpui::test]
    fn searchable_dropdown_input_accepts_focus_and_text(cx: &mut TestAppContext) {
        let _window_guard = crate::window_chrome::settings_view_test_guard();
        let (view, cx) = open(cx);
        cx.update(|_, app| {
            view.update(app, |this, cx| {
                this.page = opentaskbar_ui::settings_search::SettingsPage::Themes;
                cx.notify();
            });
        });
        redraw(cx);

        let combo = named(&tree(cx), SemanticRole::ComboBox, &loc::t("UiFontFamily"));
        dispatch(cx, &combo, SemanticAction::Expand);
        assert_eq!(
            cx.update(|_, app| view.read(app).open_dropdown.clone()),
            Some("ui-font-family".to_owned())
        );

        let placeholder = loc::t("DropdownSearchPlaceholder");
        let input = named(&tree(cx), SemanticRole::TextInput, &placeholder);
        dispatch(cx, &input, SemanticAction::Focus);
        assert!(cx.update(|window, app| view.read(app).font_picker_focus.is_focused(window)));

        let input = named(&tree(cx), SemanticRole::TextInput, &placeholder);
        assert!(input.focused, "the picker input reports keyboard focus");
        dispatch(cx, &input, SemanticAction::SetText("mono".into()));
        assert_eq!(
            cx.update(|_, app| view.read(app).font_picker.query.clone()),
            "mono"
        );
        let input = named(&tree(cx), SemanticRole::TextInput, &placeholder);
        assert_eq!(input.info.value_text.as_deref(), Some("mono"));

        crate::window_chrome::reset_window_change_signal();
    }

    #[gpui::test]
    fn stepper_edit_is_a_focused_text_input_until_committed(cx: &mut TestAppContext) {
        let _window_guard = crate::window_chrome::settings_view_test_guard();
        let (view, cx) = open(cx);
        cx.update(|_, app| {
            view.update(app, |this, cx| {
                this.settings.dock_width_mode = opentaskbar_core::settings::DockWidthMode::Pixels;
                this.settings.dock_width_pixels = 600;
                cx.notify();
            });
        });
        redraw(cx);
        let slider = with_id(&tree(cx), SemanticRole::Slider, "dock-width-value-readout");
        assert_eq!(slider.info.value_now, Some(600.0));

        cx.update(|window, app| {
            view.update(app, |this, cx| {
                this.begin_stepper_edit(
                    crate::StepperEdit {
                        id: "dock-width-value",
                        value: "600".to_owned(),
                        selection: 0..0,
                        min: 72,
                        max: 5000,
                        suffix: " px".to_owned(),
                        read: std::rc::Rc::new(|s| s.dock_width_pixels),
                        write: std::rc::Rc::new(|s, v| s.dock_width_pixels = v),
                    },
                    window,
                    cx,
                );
            });
        });
        redraw(cx);
        let nodes = tree(cx);
        let editor = with_id(&nodes, SemanticRole::TextInput, "dock-width-value-readout");
        assert!(editor.focused, "the active editor reports keyboard focus");
        assert_eq!(editor.info.value_text.as_deref(), Some("600"));
        assert_eq!(
            editor.info.name, slider.info.name,
            "the editor keeps the row name"
        );

        // Typing through the Value pattern edits the buffer, not the setting.
        dispatch(cx, &editor, SemanticAction::SetText("640".into()));
        let editor = with_id(
            &tree(cx),
            SemanticRole::TextInput,
            "dock-width-value-readout",
        );
        assert_eq!(editor.info.value_text.as_deref(), Some("640"));
        assert_eq!(
            cx.update(|_, app| view.read(app).settings.dock_width_pixels),
            600
        );

        // Commit writes the value and restores the slider semantics.
        cx.update(|_, app| {
            view.update(app, |this, cx| assert!(this.commit_stepper_edit(cx)));
        });
        redraw(cx);
        let nodes = tree(cx);
        assert!(
            nodes
                .iter()
                .all(|node| node.info.role != SemanticRole::TextInput
                    || !node
                        .path
                        .iter()
                        .any(|seg| seg.to_string().contains("dock-width-value"))),
            "no editor node remains after commit"
        );
        let slider = with_id(&nodes, SemanticRole::Slider, "dock-width-value-readout");
        assert_eq!(slider.info.value_now, Some(640.0));

        crate::window_chrome::reset_window_change_signal();
    }
}
