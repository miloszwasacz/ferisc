pub use self::pop::Pop;
pub use self::push::Push;
use super::{Clearable, Outcome, Sequential, Substage};
use educe::Educe;
use std::collections::VecDeque;
use std::num::NonZeroUsize;

/// A [`Sequential`] in-order queue.
///
/// Elements are pushed and popped in FIFO order. Pushes and pops take effect
/// at the end of the current clock cycle, making the queue suitable as a
/// pipeline register between in-order pipeline stages.
///
/// # Examples
///
/// ```
/// # use ferisc::seq::{Queue, Clearable, Sequential, Substage, IntoPipelineStage};
/// use std::num::NonZeroUsize;
/// # mod __private {
/// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
/// #     include!("queue/test_helpers.rs");
/// # }
/// # use __private::*;
///
/// // We can create a queue with capacity 4
/// let mut queue = Queue::new(NonZeroUsize::new(4).unwrap());
///
/// // We can push elements into the queue from a producer
/// Producer([1, 2].into_iter())
///     // earlier substages...
/// #    .into_pipeline_stage()
///     .substage(queue.push())
///     .execute();
///
/// // Elements are not visible until the end of the cycle
/// assert_eq!(queue.iter().len(), 0);
///
/// queue.finish_cycle();
/// assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
///
/// // We can pop elements in FIFO order
///  let mut queue2 = Queue::new(NonZeroUsize::new(4).unwrap());
///  queue
///     .pop(NonZeroUsize::new(1).unwrap())
///     .into_pipeline_stage()
///     // yields references to the popped elements, which can be cloned or copied
///     .copied()
///     .substage(queue2.push())
///     .execute();
///
/// queue.finish_cycle();
/// queue2.finish_cycle();
/// assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![2]);
/// assert_eq!(queue2.iter().copied().collect::<Vec<_>>(), vec![1]);
/// ```
#[derive(Debug)]
pub struct Queue<T> {
    buf: VecDeque<T>,
    size: NonZeroUsize,
    state: State<T>,
}

/// Internal state tracking pending operations for the current clock cycle.
#[derive(Debug, Educe)]
#[educe(Default)]
struct State<T> {
    /// Elements scheduled to be pushed at the end of the current cycle.
    pushed: VecDeque<T>,
    /// Number of elements scheduled to be popped at the end of the current cycle.
    popped: usize,
    /// Whether the queue is scheduled to be cleared at the end of the current cycle.
    cleared: bool,
    /// Number of elements scheduled to be drained from the back at the end of the current cycle.
    drained: Option<NonZeroUsize>,
}

impl<T> Queue<T> {
    /// Creates a new queue with the given maximum `size`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::Queue;
    /// use std::num::NonZeroUsize;
    ///
    /// let queue = Queue::<u32>::new(NonZeroUsize::new(4).unwrap());
    /// assert_eq!(queue.size(), NonZeroUsize::new(4).unwrap());
    /// ```
    pub fn new(size: NonZeroUsize) -> Self {
        Self {
            buf: VecDeque::with_capacity(size.get()),
            size,
            state: Default::default(),
        }
    }

    /// Returns the maximal capacity of the queue.
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::Queue;
    /// use std::num::NonZeroUsize;
    ///
    /// let queue = Queue::<u32>::new(NonZeroUsize::new(4).unwrap());
    /// assert_eq!(queue.size(), NonZeroUsize::new(4).unwrap());
    /// ```
    pub fn size(&self) -> NonZeroUsize {
        self.size
    }

    /// Returns an iterator over all elements currently stored in the queue.
    ///
    /// Note that this does not include any new [pushed](Self::push) elements
    /// and still includes all [popped](Self::pop) elements.
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::{Queue, Sequential, Substage, IntoPipelineStage};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// Producer([10, 20].into_iter())
    ///     // earlier substages...
    /// #    .into_pipeline_stage()
    ///     .substage(queue.push())
    ///     .execute();
    ///
    /// // Pushed elements are not visible yet
    /// assert_eq!(queue.iter().len(), 0);
    ///
    /// queue.finish_cycle();
    /// assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![10, 20]);
    /// ```
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &T> + ExactSizeIterator {
        self.buf.iter()
    }

    /// Returns a [`Pop`] substage for popping elements from the front of the queue.
    ///
    /// Elements are popped in FIFO order, matching the order they were
    /// [pushed](Self::push). This is useful when chaining in-order pipeline stages,
    /// such as decoding or register renaming, with queues between them acting
    /// as pipeline registers.
    ///
    /// The `width` parameter limits how many elements can be popped in a single
    /// clock cycle.
    ///
    /// Note that elements are only removed at the _END_ of the current
    /// [clock cycle](Sequential::finish_cycle).
    ///
    /// <div class="warning">
    ///
    /// This method should only be called once per clock cycle, but for
    /// performance reasons, this is only enforced when compiling with
    /// `debug_assertions` enabled. Make sure all call sites conform to this
    /// requirement.
    ///
    /// </div>
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::{Queue, Sequential, Substage, IntoPipelineStage};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut queue1 = Queue::new(NonZeroUsize::new(4).unwrap());
    /// // Initialize the queue with [10, 20]...
    /// # init_queue_with(&mut queue1, [10, 20]);
    ///
    /// // Pop up to 1 element
    /// let width = NonZeroUsize::new(1).unwrap();
    /// let mut queue2 = Queue::new(NonZeroUsize::new(4).unwrap());
    /// queue1
    ///    .pop(width)
    ///    .into_pipeline_stage()
    ///    .copied()
    ///    .substage(queue2.push())
    ///    .execute();
    ///
    /// queue1.finish_cycle();
    /// queue2.finish_cycle();
    /// assert_eq!(queue1.iter().copied().collect::<Vec<_>>(), vec![20]);
    /// assert_eq!(queue2.iter().copied().collect::<Vec<_>>(), vec![10]);
    /// ```
    pub fn pop(&mut self, width: NonZeroUsize) -> Pop<'_, T> {
        Pop::new(self, width)
    }

    /// Returns a [`Push`] substage for pushing new elements into the back of the queue.
    ///
    /// Elements are pushed in the order of their arrival. It is up to the
    /// user of this substage to ensure that the incoming elements are in the correct
    /// order[^1].
    ///
    /// The push substage will automatically stop accepting new elements when the
    /// queue reaches its capacity, returning [`Outcome::Stop`].
    ///
    /// Note that elements are only committed at the _END_ of the current
    /// [clock cycle](Sequential::finish_cycle).
    ///
    /// <div class="warning">
    ///
    /// This method should only be called once per clock cycle, but for
    /// performance reasons, this is only enforced when compiling with
    /// `debug_assertions` enabled. Make sure all call sites conform to this
    /// requirement.
    ///
    /// </div>
    ///
    /// [^1]: [Popping](Self::pop) from another in-order queue can guarantee this.
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::{Queue, Sequential, Substage, IntoPipelineStage};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let size = NonZeroUsize::new(2).unwrap();
    /// let mut queue = Queue::new(size);
    /// Producer([10, 20, 30].into_iter())
    ///     // earlier substages...
    /// #    .into_pipeline_stage()
    ///     .substage(queue.push())
    ///     .execute();
    /// queue.finish_cycle();
    ///
    /// // Only up to `size` elements are pushed.
    /// assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![10, 20]);
    /// ```
    pub fn push(&mut self) -> Push<'_, T> {
        Push::new(self)
    }

    /// Schedules the last `count` elements to be removed from the back of the queue,
    /// returning an iterator over them.
    ///
    /// The iterator yields elements in reverse order: the first element yielded
    /// is the _LAST_ element of the queue.
    ///
    /// Elements are only removed at the _END_ of the current
    /// [clock cycle](Sequential::finish_cycle).
    ///
    /// <div class="warning">
    ///
    /// This method should only be called once per clock cycle, but for
    /// performance reasons, this is only enforced when compiling with
    /// `debug_assertions` enabled. Make sure all call sites conform to this
    /// requirement.
    ///
    /// Additionally, the same element must not be both drained and popped
    ///
    /// </div>
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::{Queue, Sequential, Substage, IntoPipelineStage};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// // Initialize the queue with [10, 20, 30]...
    /// # init_queue_with(&mut queue, [10, 20, 30]);
    ///
    /// // Drain the last 2 elements
    /// let drained: Vec<_> = queue.drain_back(2).copied().collect();
    /// assert_eq!(drained, vec![30, 20]);
    ///
    /// queue.finish_cycle();
    /// assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![10]);
    /// ```
    pub fn drain_back(&mut self, count: usize) -> impl ExactSizeIterator<Item = &T> {
        debug_assert!(
            self.state.drained.is_none(),
            "cannot drain more than once in a clock cycle"
        );
        debug_assert!(
            self.state.popped <= self.buf.len().saturating_sub(count),
            "some elements are both popped and drained"
        );

        let drained = self.buf.iter().rev().take(count);
        self.state.drained = NonZeroUsize::new(drained.len());
        drained
    }
}

//TODO Replace with specialization once it gets stabilized
impl<T: Sequential> Queue<T> {
    /// Marks the end of the clock cycle, finalizing any outstanding operations
    /// on both the queue and the contained elements.
    ///
    /// This method first finalizes the queue itself, then calls
    /// [`Sequential::finish_cycle()`] on each contained element. Use this version
    /// when `T` implements [`Sequential`]; otherwise, use the trait method directly.
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::{Buf, Queue, Sequential, Substage, IntoPipelineStage};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut buf = Buf::new(10);
    /// buf.write(20);
    ///
    /// let mut queue = Queue::new(NonZeroUsize::new(2).unwrap());
    /// Producer([buf].into_iter())
    ///     // earlier substages...
    /// #    .into_pipeline_stage()
    ///     .substage(queue.push())
    ///     .execute();
    ///
    /// queue.finish_cycle();
    /// assert_eq!(queue.iter().map(Buf::read_copied).collect::<Vec<_>>(), vec![20]);
    /// ```
    pub fn finish_cycle(&mut self) {
        Sequential::finish_cycle(self);
        self.buf.iter_mut().for_each(Sequential::finish_cycle);
    }
}

impl<T: Clone> Clone for Queue<T> {
    fn clone(&self) -> Self {
        Self {
            buf: self.buf.clone(),
            size: self.size,
            state: Default::default(),
        }
    }
}

impl<T> Sequential for Queue<T> {
    /// Marks the end of the clock cycle, finalizing any outstanding operations.
    ///
    /// <div class="warning">
    ///
    /// This method updates the state of _ONLY_ the queue, not the contained elements.
    /// If `T` also implements [`Sequential`], then the [specialized version](Queue::finish_cycle)
    /// should be used instead of this one.
    ///
    /// </div>
    fn finish_cycle(&mut self) {
        let State {
            mut pushed,
            popped,
            cleared,
            drained,
        } = std::mem::take(&mut self.state);

        // Clear
        if cleared {
            self.buf.clear();
            return;
        }

        // Drain back
        if let Some(drained) = drained {
            self.buf.truncate(self.buf.len() - drained.get());
        }

        // Pop
        drop(self.buf.drain(..popped));

        // Push
        self.buf.append(&mut pushed);
    }
}

impl<T> Clearable for Queue<T> {
    /// Clears the queue at the end of the current clock cycle,
    /// removing all elements.
    ///
    /// Clearing takes precedence over any pending pushes, pops, or drains.
    ///
    /// # Examples
    ///
    /// ```
    /// # use ferisc::seq::{Queue, Clearable, Sequential, Substage, IntoPipelineStage};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// // Initialize the queue with [10, 20]...
    /// # init_queue_with(&mut queue, [10, 20]);
    ///
    /// queue.clear();
    /// queue.finish_cycle();
    /// assert_eq!(queue.iter().len(), 0);
    /// ```
    fn clear(&mut self) {
        self.state.cleared = true;
    }
}

mod pop {
    use super::*;
    use std::collections::vec_deque::Iter;
    use std::iter::Take;

    /// A pipeline [`Substage`] for popping items from a [`Queue`].
    pub struct Pop<'a, T> {
        items: Take<Iter<'a, T>>,
        popped: &'a mut usize,
        #[cfg(debug_assertions)]
        max: usize,
    }

    impl<'a, T> Pop<'a, T> {
        pub(super) fn new(queue: &'a mut Queue<T>, width: NonZeroUsize) -> Self {
            debug_assert_eq!(
                queue.state.popped, 0,
                "cannot pop more than once in a clock cycle"
            );

            Self {
                items: queue.buf.iter().take(width.get()),
                popped: &mut queue.state.popped,
                #[cfg(debug_assertions)]
                max: queue.buf.len() - queue.state.drained.map_or(0, NonZeroUsize::get),
            }
        }
    }

    impl<'a, T> Substage for Pop<'a, T> {
        type In = ();
        type Out = &'a T;
        type Extra = ();
        type Err = !;

        fn start(&mut self, (): Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
            self.items.next().into()
        }

        fn finish(&mut self, (): Self::Extra) {
            *self.popped += 1;
        }
    }

    #[cfg(debug_assertions)]
    impl<T> Drop for Pop<'_, T> {
        fn drop(&mut self) {
            debug_assert!(
                *self.popped <= self.max,
                "some elements are both popped and drained"
            );
        }
    }
}

mod push {
    use super::*;

    /// A pipeline [`Substage`] for pushing items into a [`Queue`].
    pub struct Push<'a, T> {
        new: &'a mut VecDeque<T>,
        max_size: usize,
    }

    impl<'a, T> Push<'a, T> {
        pub(super) fn new(queue: &'a mut Queue<T>) -> Self {
            debug_assert!(
                queue.state.pushed.is_empty(),
                "cannot push more than once in a clock cycle"
            );

            Self {
                new: &mut queue.state.pushed,
                max_size: queue.size.get() - queue.buf.len() + queue.state.popped,
            }
        }
    }

    impl<'a, T> Substage for Push<'a, T> {
        type In = T;
        type Out = ();
        type Extra = T;
        type Err = !;

        fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
            if self.new.len() < self.max_size {
                Outcome::Ok((), input)
            } else {
                Outcome::Stop
            }
        }

        fn finish(&mut self, extra: Self::Extra) {
            self.new.push_back(extra);
            debug_assert!(self.new.len() <= self.max_size);
        }
    }
}

#[cfg(test)]
mod tests {
    use self::helpers::*;
    use super::*;
    use crate::seq::IntoPipelineStage;

    mod helpers {
        use super::*;

        pub fn make_queue<T>() -> Queue<T> {
            Queue::new(NonZeroUsize::new(4).unwrap())
        }

        pub fn make_queue_with<T, I>(items: I) -> Queue<T>
        where
            I: IntoIterator<Item = T, IntoIter: ExactSizeIterator>,
        {
            let iter = items.into_iter();
            let mut queue = Queue::new(NonZeroUsize::new(iter.len()).expect("should not be empty"));
            init_queue_with(&mut queue, iter);
            queue
        }

        pub const fn nz(n: usize) -> NonZeroUsize {
            NonZeroUsize::new(n).unwrap()
        }

        include!("queue/test_helpers.rs");

        #[derive(Debug)]
        pub struct Consumer<'a, T>(pub &'a mut Vec<T>);

        impl<'a, T> Substage for Consumer<'a, T> {
            type In = T;
            type Out = ();
            type Extra = T;
            type Err = !;

            fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
                Outcome::Ok((), input)
            }

            fn finish(&mut self, extra: Self::Extra) {
                self.0.push(extra);
            }
        }
    }

    #[test]
    fn clone_does_not_preserve_pending_state() {
        let mut queue = make_queue();
        Producer([10].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();

        // Pending push is not yet committed
        let mut cloned = queue.clone();
        assert_eq!(
            queue.iter().copied().collect::<Vec<_>>(),
            cloned.iter().copied().collect::<Vec<_>>(),
        );
        assert_eq!(queue.size(), cloned.size());

        queue.finish_cycle();
        cloned.finish_cycle();
        // Original executed the push; clone did not
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![10]);
        assert_eq!(cloned.iter().len(), 0);
    }

    #[test]
    fn size_independent_of_length() {
        const SIZE: NonZeroUsize = nz(4);
        let mut queue = Queue::new(SIZE);
        Producer((1..).into_iter().take(SIZE.get() - 1))
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();

        assert_eq!(queue.size(), SIZE);
        assert_ne!(queue.size().get(), queue.iter().len());

        queue.finish_cycle();
        assert_eq!(queue.size(), SIZE);
        assert_ne!(queue.size().get(), queue.iter().len());
    }

    #[test]
    fn iter_after_drain_back_before_finish() {
        let mut queue = make_queue_with([1, 2, 3]);

        let drained: Vec<_> = queue.drain_back(1).copied().collect();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(drained, vec![3]);

        queue.finish_cycle();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn pop_on_empty_queue() {
        let mut queue: Queue<u32> = make_queue();
        let mut out = Vec::new();
        queue
            .pop(nz(2))
            .into_pipeline_stage()
            .copied()
            .substage(Consumer(&mut out))
            .execute();
        queue.finish_cycle();

        assert_eq!(queue.iter().len(), 0);
        assert_eq!(out.len(), 0);
    }

    #[test]
    fn pop_width_larger_than_available() {
        let mut queue = Queue::new(nz(2));
        Producer([1, 2].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();

        let mut popped = Vec::new();
        queue
            .pop(nz(10))
            .into_pipeline_stage()
            .copied()
            .substage(Consumer(&mut popped))
            .execute();
        queue.finish_cycle();
        assert_eq!(popped, vec![1, 2]);
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn pop_returns_references_to_existing_elements() {
        let mut queue = make_queue_with([String::from("hello")]);

        let expected = queue.buf.front().expect("queue should not be empty") as *const _;
        let mut popped = Vec::new();
        queue
            .pop(nz(1))
            .into_pipeline_stage()
            .substage(Consumer(&mut popped))
            .execute();

        let popped = popped.pop().expect("popped should not be empty");
        assert!(std::ptr::addr_eq(expected, popped));
    }

    #[test]
    fn push_after_pop_in_same_cycle() {
        let mut queue = make_queue_with([1]);

        // Pop 1 element and push 1 element in the same cycle
        let mut popped = Vec::new();
        queue
            .pop(nz(1))
            .into_pipeline_stage()
            .copied()
            .substage(Consumer(&mut popped))
            .execute();
        Producer([2].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();
        assert_eq!(popped, vec![1]);
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn push_stop_at_capacity() {
        let mut queue = Queue::new(nz(2));
        Producer([1, 2, 3].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn push_uses_popped_capacity() {
        // When elements are popped in the same cycle, push can use that freed capacity.
        let mut queue = Queue::new(nz(2));
        Producer([1, 2].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();

        let mut popped = Vec::new();
        queue
            .pop(nz(1))
            .into_pipeline_stage()
            .copied()
            .substage(Consumer(&mut popped))
            .execute();
        let mut pushed = Vec::new();
        Producer([3, 4].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .substage(Consumer(&mut pushed))
            .execute();
        queue.finish_cycle();
        assert_eq!(popped, vec![1]);
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![2, 3]);
    }

    #[test]
    fn multi_cycle_push_and_pop() {
        let mut queue = make_queue();

        // Cycle 1
        Producer([1, 2].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);

        // Cycle 2
        let mut popped = Vec::new();
        queue
            .pop(nz(1))
            .into_pipeline_stage()
            .copied()
            .substage(Consumer(&mut popped))
            .execute();
        Producer([3].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();
        assert_eq!(popped, vec![1]);
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![2, 3]);
    }

    #[test]
    fn drain_back_with_zero_count() {
        let mut queue = make_queue_with([1]);

        {
            let drained = queue.drain_back(0);
            assert_eq!(drained.len(), 0);
        }
        queue.finish_cycle();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn drain_back_more_than_available() {
        let mut queue = make_queue_with([1, 2]);

        let drained: Vec<_> = queue.drain_back(10).copied().collect();
        queue.finish_cycle();
        assert_eq!(drained, vec![2, 1]);
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn drain_back_on_empty_queue() {
        let mut queue: Queue<u32> = make_queue();
        let drained = queue.drain_back(2);
        assert_eq!(drained.len(), 0);
    }

    #[test]
    fn drain_back_reverses_order() {
        let mut queue = make_queue_with([1, 2, 3]);

        let drained: Vec<_> = queue.drain_back(2).copied().collect();
        assert_eq!(drained, vec![3, 2]); // reverse order
        queue.finish_cycle();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn clear_applied_after_finish_cycle() {
        let mut queue = make_queue_with([1, 2]);

        queue.clear();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
        queue.finish_cycle();
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn clear_overrides_push() {
        let mut queue = make_queue();
        Producer([1].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.clear();
        queue.finish_cycle();
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn clear_overrides_pop() {
        let mut queue = make_queue_with([1, 2]);

        let mut popped = Vec::new();
        queue
            .pop(nz(1))
            .into_pipeline_stage()
            .copied()
            .substage(Consumer(&mut popped))
            .execute();
        queue.clear();
        queue.finish_cycle();
        assert_eq!(popped, vec![1]);
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn clear_overrides_drain() {
        let mut queue = make_queue_with([1, 2]);

        let drained: Vec<_> = queue.drain_back(1).copied().collect();
        queue.clear();
        queue.finish_cycle();
        assert_eq!(drained, vec![2]);
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn finish_cycle_with_no_operations() {
        let mut queue: Queue<u32> = make_queue();
        queue.finish_cycle();
        queue.finish_cycle();
        assert_eq!(queue.iter().len(), 0);
    }

    #[test]
    fn finish_cycle_propagates() {
        use crate::seq::Buf;

        let mut queue = Queue::new(nz(2));
        let mut buf = Buf::new(1);
        buf.write(2);
        Producer([buf].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        queue.finish_cycle();
        assert_eq!(
            queue.iter().map(Buf::read_copied).collect::<Vec<_>>(),
            vec![2]
        );
    }

    #[test]
    fn sequential_finish_cycle_does_not_propagate() {
        use crate::seq::Buf;

        let mut queue = Queue::new(nz(2));
        let mut buf = Buf::new(1);
        buf.write(2);
        Producer([buf].into_iter())
            .into_pipeline_stage()
            .substage(queue.push())
            .execute();
        Sequential::finish_cycle(&mut queue);
        assert_eq!(
            queue.iter().map(Buf::read_copied).collect::<Vec<_>>(),
            vec![1]
        );
    }

    #[cfg(debug_assertions)]
    mod debug_assertions {
        use super::*;

        #[test]
        #[should_panic(expected = "cannot pop more than once in a clock cycle")]
        fn double_pop_panics() {
            let mut queue = make_queue_with([1, 2]);

            let mut out1 = Vec::new();
            queue
                .pop(nz(1))
                .into_pipeline_stage()
                .copied()
                .substage(Consumer(&mut out1))
                .execute();

            let mut out2 = Vec::new();
            queue
                .pop(nz(1))
                .into_pipeline_stage()
                .copied()
                .substage(Consumer(&mut out2))
                .execute();
        }

        #[test]
        #[should_panic(expected = "cannot push more than once in a clock cycle")]
        fn double_push_panics() {
            let mut queue = make_queue();
            Producer([1].into_iter())
                .into_pipeline_stage()
                .substage(queue.push())
                .execute();

            Producer([2].into_iter())
                .into_pipeline_stage()
                .substage(queue.push())
                .execute();
        }

        #[test]
        #[should_panic(expected = "cannot drain more than once in a clock cycle")]
        fn double_drain_back_panics() {
            let mut queue = make_queue_with([1, 2]);

            let _ = queue.drain_back(1);
            let _ = queue.drain_back(1);
        }

        #[test]
        fn double_clear_does_not_panic() {
            let mut queue = make_queue_with([1]);

            queue.clear();
            queue.clear();
        }

        #[test]
        #[should_panic(expected = "some elements are both popped and drained")]
        fn pop_and_drain_overlap_panics() {
            let mut queue = make_queue_with([1, 2]);

            // Pop first
            queue
                .pop(nz(2))
                .into_pipeline_stage()
                .copied()
                .substage(Consumer(&mut Vec::new()))
                .execute();

            // Drain second
            let _ = queue.drain_back(1);
        }

        #[test]
        #[should_panic(expected = "some elements are both popped and drained")]
        fn drain_and_pop_panics() {
            let mut queue = make_queue_with([1, 2]);

            // Drain first
            let _ = queue.drain_back(1);

            // Pop second
            queue
                .pop(nz(2))
                .into_pipeline_stage()
                .copied()
                .substage(Consumer(&mut Vec::new()))
                .execute();
        }

        #[test]
        fn pop_allowed_after_finish_cycle() {
            let mut queue = make_queue_with([1, 2]);

            // First pop: pop 1 element
            let mut out1 = Vec::new();
            queue
                .pop(nz(1))
                .into_pipeline_stage()
                .copied()
                .substage(Consumer(&mut out1))
                .execute();
            queue.finish_cycle();
            assert_eq!(out1, vec![1]);
            assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![2]);

            let mut out2 = Vec::new();
            queue
                .pop(nz(1))
                .into_pipeline_stage()
                .copied()
                .substage(Consumer(&mut out2))
                .execute();
            queue.finish_cycle();
            assert_eq!(out2, vec![2]);
            assert_eq!(queue.iter().len(), 0);
        }

        #[test]
        fn push_allowed_after_finish_cycle() {
            let mut queue = make_queue();
            Producer([1].into_iter())
                .into_pipeline_stage()
                .substage(queue.push())
                .execute();
            queue.finish_cycle();

            Producer([2].into_iter())
                .into_pipeline_stage()
                .substage(queue.push())
                .execute();
            queue.finish_cycle();
            assert_eq!(queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
        }

        #[test]
        fn drain_allowed_after_finish_cycle() {
            let mut queue = make_queue_with([1, 2]);

            let drained: Vec<_> = queue.drain_back(1).copied().collect();
            assert_eq!(drained, vec![2]);

            queue.finish_cycle();

            let drained: Vec<_> = queue.drain_back(1).copied().collect();
            assert_eq!(drained, vec![1]);
        }
    }
}
