//! Split the two traversal directions at the DFS numbering boundary.
use crate::{AnalysisError, Control, dense::AnalysisRow, solve};
use std::io;

/// DFS numbers in dense object order and tree parents in DFS order.
pub struct Preorder {
    number: Vec<u32>,
    parent: Vec<u32>,
}

fn bad(message: &str) -> AnalysisError {
    AnalysisError::InvalidGraph(message.into())
}

impl Preorder {
    /// Traverse the forward CSR once. Each edge and object index fits u32.
    /// No predecessor lists or dense-to-address lookups are required.
    pub fn traverse(
        offsets: &[u32],
        targets: &[u32],
        roots: &[u32],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, AnalysisError> {
        let mut control = Control::new(cancel)?;
        let n = offsets
            .len()
            .checked_sub(1)
            .ok_or_else(|| bad("missing CSR sentinel"))?;
        if n >= u32::MAX as usize
            || n.checked_add(2).is_none()
            || offsets[0] != 0
            || offsets[n] as usize != targets.len()
        {
            return Err(bad("invalid forward CSR dimensions"));
        }
        for pair in offsets.windows(2) {
            control.tick()?;
            if pair[0] > pair[1] {
                return Err(bad("nonmonotonic CSR offsets"));
            }
        }
        for &id in targets.iter().chain(roots) {
            control.tick()?;
            if id as usize >= n {
                return Err(bad("vertex outside forward CSR"));
            }
        }
        let mut number = vec![0; n];
        let mut parent = Vec::with_capacity(n + 2);
        parent.extend([0, 0]);
        let mut stack = Vec::new();
        for &root in roots {
            control.tick()?;
            if number[root as usize] != 0 {
                continue;
            }
            number[root as usize] = parent.len() as u32;
            parent.push(1);
            stack.push((root, offsets[root as usize]));
            while let Some(&mut (node, ref mut cursor)) = stack.last_mut() {
                control.tick()?;
                if *cursor == offsets[node as usize + 1] {
                    stack.pop();
                    continue;
                }
                let child = targets[*cursor as usize] as usize;
                *cursor += 1;
                if number[child] == 0 {
                    number[child] = parent.len() as u32;
                    parent.push(number[node as usize]);
                    stack.push((child as u32, offsets[child]));
                }
            }
        }
        control.finish()?;
        Ok(Self { number, parent })
    }

    /// Zero denotes an unreachable vertex. One is reserved for the virtual root.
    pub fn numbers(&self) -> &[u32] {
        &self.number
    }

    /// Includes the two reserved positions at the start of DFS-indexed columns.
    pub fn slots(&self) -> usize {
        self.parent.len()
    }

    /// Consume one zero-terminated predecessor row per reachable node, in
    /// descending DFS order, including predecessor 1 for every GC root. Sizes
    /// follow original dense order and are read after releasing LT scratch.
    pub fn rows(
        self,
        mut predecessors: impl Iterator<Item = io::Result<u32>>,
        mut sizes: impl Iterator<Item = io::Result<u64>>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Box<dyn ExactSizeIterator<Item = AnalysisRow>>, AnalysisError> {
        let mut control = Control::new(cancel)?;
        let Self { number, parent } = self;
        let idom = solve(parent, &mut control, |_, _| {
            let p = read(&mut predecessors)?;
            Ok((p != 0).then_some(p))
        })?;
        if predecessors.next().is_some() {
            return Err(bad("extra predecessor data"));
        }
        let mut vertex = vec![0u32; idom.len()];
        let mut sums = vec![0u64; idom.len()];
        for (dense, &i) in number.iter().enumerate() {
            control.tick()?;
            let size = read(&mut sizes)?;
            if i != 0 {
                vertex[i as usize] = dense as u32;
                sums[i as usize] = size;
            }
        }
        if sizes.next().is_some() {
            return Err(bad("extra shallow sizes"));
        }
        for i in (2..idom.len()).rev() {
            control.tick()?;
            let p = idom[i] as usize;
            if p == 0 || p >= i {
                return Err(bad("invalid immediate dominator"));
            }
            sums[p] = sums[p]
                .checked_add(sums[i])
                .ok_or(AnalysisError::SizeOverflow("retained size"))?;
        }
        control.finish()?;
        Ok(Box::new(number.into_iter().map(move |i| {
            if i == 0 {
                return (None, None);
            }
            let p = idom[i as usize] as usize;
            ((p > 1).then(|| vertex[p]), Some(sums[i as usize]))
        })))
    }
}

fn read<T>(items: &mut impl Iterator<Item = io::Result<T>>) -> Result<T, AnalysisError> {
    items
        .next()
        .ok_or_else(|| bad("truncated import column"))?
        .map_err(|e| AnalysisError::Scratch(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_root_unreachable_and_zero_size_are_distinct() -> Result<(), AnalysisError> {
        let order = Preorder::traverse(&[0, 1, 2, 2, 3], &[1, 2, 2], &[0, 1], &|| false)?;
        assert_eq!(order.numbers(), &[2, 3, 4, 0]);
        let rows = order.rows(
            [3, 0, 2, 1, 0, 1, 0].into_iter().map(Ok),
            [5, 7, 0, 13].into_iter().map(Ok),
            &|| false,
        )?;
        assert_eq!(
            rows.collect::<Vec<_>>(),
            [
                (None, Some(5)),
                (None, Some(7)),
                (Some(1), Some(0)),
                (None, None)
            ]
        );
        Ok(())
    }

    #[test]
    fn rejects_bad_csr_truncated_input_io_overflow_and_cancel() -> Result<(), AnalysisError> {
        assert!(Preorder::traverse(&[0, 1], &[1], &[], &|| false).is_err());
        assert!(Preorder::traverse(&[0, 1, 0], &[], &[], &|| false).is_err());
        let order = || Preorder::traverse(&[0, 1, 1], &[1], &[0], &|| false);
        let sizes = || [Ok(1), Ok(2)].into_iter();
        let edges = || [2, 0, 1, 0].into_iter().map(Ok);
        assert!(
            order()?
                .rows([Ok(2)].into_iter(), sizes(), &|| false)
                .is_err()
        );
        assert!(
            order()?
                .rows([Ok(4), Ok(0)].into_iter(), sizes(), &|| false)
                .is_err()
        );
        assert!(matches!(
            order()?.rows(
                [Err(io::Error::other("read"))].into_iter(),
                sizes(),
                &|| false
            ),
            Err(AnalysisError::Scratch(_))
        ));
        assert!(matches!(
            order()?.rows(edges(), [Ok(u64::MAX), Ok(1)].into_iter(), &|| false),
            Err(AnalysisError::SizeOverflow(_))
        ));
        assert!(matches!(
            order()?.rows(edges(), sizes(), &|| true),
            Err(AnalysisError::Cancelled)
        ));
        Ok(())
    }
}
