use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitAxis {
    Columns,
    Rows,
}

#[derive(Clone, Debug)]
pub(crate) enum SplitNode {
    Leaf {
        tab: usize,
    },
    Split {
        axis: SplitAxis,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

impl SplitNode {
    pub(crate) fn contains(&self, tab: usize) -> bool {
        match self {
            SplitNode::Leaf { tab: t } => *t == tab,
            SplitNode::Split { first, second, .. } => first.contains(tab) || second.contains(tab),
        }
    }

    pub(crate) fn collect(
        &self,
        area: Rect,
        gap: f32,
        rects: &mut Vec<(usize, Rect)>,
        handles: &mut Vec<SplitHandleUi>,
        path: Vec<bool>,
    ) {
        match self {
            SplitNode::Leaf { tab } => rects.push((*tab, area)),
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let ratio = ratio.clamp(0.1, 0.9);
                let (a, b, divider) = match axis {
                    SplitAxis::Columns => {
                        let first_w = ((area.w - gap) * ratio).max(1.0);
                        let second_w = (area.w - gap - first_w).max(1.0);
                        (
                            Rect::new(area.x, area.y, first_w, area.h),
                            Rect::new(area.x + first_w + gap, area.y, second_w, area.h),
                            Rect::new(area.x + first_w, area.y, gap, area.h),
                        )
                    }
                    SplitAxis::Rows => {
                        let first_h = ((area.h - gap) * ratio).max(1.0);
                        let second_h = (area.h - gap - first_h).max(1.0);
                        (
                            Rect::new(area.x, area.y, area.w, first_h),
                            Rect::new(area.x, area.y + first_h + gap, area.w, second_h),
                            Rect::new(area.x, area.y + first_h, area.w, gap),
                        )
                    }
                };
                handles.push(SplitHandleUi {
                    path: path.clone(),
                    columns: *axis == SplitAxis::Columns,
                    area,
                    rect: divider,
                });
                let mut first_path = path.clone();
                first_path.push(false);
                first.collect(a, gap, rects, handles, first_path);
                let mut second_path = path;
                second_path.push(true);
                second.collect(b, gap, rects, handles, second_path);
            }
        }
    }

    pub(crate) fn replace_leaf(&mut self, tab: usize, replacement: SplitNode) -> bool {
        match self {
            SplitNode::Leaf { tab: t } => {
                if *t == tab {
                    *self = replacement;
                    true
                } else {
                    false
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.replace_leaf(tab, replacement.clone())
                    || second.replace_leaf(tab, replacement)
            }
        }
    }

    pub(crate) fn remove_tab(self, tab: usize) -> Option<SplitNode> {
        match self {
            SplitNode::Leaf { tab: t } => {
                if t == tab {
                    None
                } else {
                    Some(SplitNode::Leaf { tab: t })
                }
            }
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.remove_tab(tab), second.remove_tab(tab)) {
                (Some(a), Some(b)) => Some(SplitNode::Split {
                    axis,
                    ratio,
                    first: Box::new(a),
                    second: Box::new(b),
                }),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            },
        }
    }

    /// Reset every split in the tree to an even 50/50 ratio.
    pub(crate) fn equalize(&mut self) {
        match self {
            SplitNode::Leaf { .. } => {}
            SplitNode::Split {
                ratio,
                first,
                second,
                ..
            } => {
                *ratio = 0.5;
                first.equalize();
                second.equalize();
            }
        }
    }

    /// Flip Columns <-> Rows along the path to `tab`.
    pub(crate) fn rotate_axis(&mut self, tab: usize) {
        if let SplitNode::Split {
            axis,
            first,
            second,
            ..
        } = self
        {
            if first.contains(tab) {
                first.rotate_axis(tab);
                *axis = match axis {
                    SplitAxis::Columns => SplitAxis::Rows,
                    SplitAxis::Rows => SplitAxis::Columns,
                };
            } else if second.contains(tab) {
                second.rotate_axis(tab);
                *axis = match axis {
                    SplitAxis::Columns => SplitAxis::Rows,
                    SplitAxis::Rows => SplitAxis::Columns,
                };
            }
        }
    }

    /// Exchange the positions of two leaves without dropping either pane.
    pub(crate) fn swap_tabs(&mut self, a: usize, b: usize) {
        match self {
            SplitNode::Leaf { tab } => {
                if *tab == a {
                    *tab = b;
                } else if *tab == b {
                    *tab = a;
                }
            }
            SplitNode::Split { first, second, .. } => {
                first.swap_tabs(a, b);
                second.swap_tabs(a, b);
            }
        }
    }

    pub(crate) fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        let Some((&head, tail)) = path.split_first() else {
            if let SplitNode::Split { ratio: r, .. } = self {
                *r = ratio.clamp(0.1, 0.9);
            }
            return;
        };
        if let SplitNode::Split { first, second, .. } = self {
            if head {
                second.set_ratio(tail, ratio);
            } else {
                first.set_ratio(tail, ratio);
            }
        }
    }

    pub(crate) fn leaf_tabs(&self, out: &mut Vec<usize>) {
        match self {
            SplitNode::Leaf { tab } => out.push(*tab),
            SplitNode::Split { first, second, .. } => {
                first.leaf_tabs(out);
                second.leaf_tabs(out);
            }
        }
    }

    pub(crate) fn to_json(&self, tab_ids: &[usize]) -> serde_json::Value {
        match self {
            SplitNode::Leaf { tab } => {
                let index = tab_ids.iter().position(|id| id == tab).unwrap_or(0);
                serde_json::json!({ "leaf": index })
            }
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => serde_json::json!({
                "axis": if *axis == SplitAxis::Columns { "columns" } else { "rows" },
                "ratio": ratio,
                "first": first.to_json(tab_ids),
                "second": second.to_json(tab_ids),
            }),
        }
    }

    pub(crate) fn from_json(value: &serde_json::Value, tab_ids: &[usize]) -> Option<SplitNode> {
        let obj = value.as_object()?;
        if let Some(index) = obj.get("leaf").and_then(|v| v.as_u64()) {
            let tab = *tab_ids.get(index as usize)?;
            return Some(SplitNode::Leaf { tab });
        }
        let axis = match obj.get("axis").and_then(|v| v.as_str())? {
            "columns" => SplitAxis::Columns,
            "rows" => SplitAxis::Rows,
            _ => return None,
        };
        let ratio = obj.get("ratio").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
        let first = Box::new(SplitNode::from_json(obj.get("first")?, tab_ids)?);
        let second = Box::new(SplitNode::from_json(obj.get("second")?, tab_ids)?);
        Some(SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        })
    }
}

pub(crate) struct PendingGroup<'a> {
    pub(crate) cwds: Vec<Option<String>>,
    pub(crate) custom_titles: Vec<Option<String>>,
    pub(crate) kinds: Vec<TabKind>,
    pub(crate) active: usize,
    pub(crate) split: Option<&'a serde_json::Value>,
}

#[derive(Clone)]
pub(crate) struct SplitDrag {
    pub(crate) path: Vec<bool>,
    pub(crate) axis: SplitAxis,
    pub(crate) area: Rect,
}
