use self::substage::{Cloned, Compose, ComposeFallible, Copied, Map, MapErr};
pub use self::substage::{Outcome, Substage};

pub mod substage;

/// A transaction-based pipeline stage definition.
///
/// A `PipelineStage` chains multiple [`Substage`] transformations together, forming
/// a single-clock-cycle operation. It is most useful for paths between two queues
/// with some kind of transformation applied, such as decoding or register renaming.
///
/// The stage is lazy: calling methods like [`substage()`](PipelineStage::substage),
/// [`map()`](PipelineStage::map), etc. only builds the definition. Processing begins
/// only when [`execute()`](PipelineStage::execute) or [`try_execute()`](PipelineStage::try_execute)
/// is called.
///
/// During execution, all substages are evaluated in order. If every substage
/// succeeds, their effects are applied in reverse order. If any substage stops
/// or produces an error, the entire iteration is discarded and no substage
/// effect is committed.
///
/// Creating a whole pipeline can be done using a DSL defined by the
/// [`ferisc_macros::pipeline!`](ferisc_macros::pipeline) macro.
///
/// For usage examples, see [`PipelineStage::execute()`].
pub struct PipelineStage<S>(S);

impl<S> PipelineStage<S> {
    /// Starts a new pipeline stage definition.
    ///
    /// The definition must start with a "producer" substage - one that
    /// generates elements, such as popping them out of a queue
    /// (i.e., a `Substage<In = ()>`).
    ///
    /// The stage definition is lazy: no processing occurs until
    /// [`execute()`](PipelineStage::execute) or [`try_execute()`](PipelineStage::try_execute)
    /// is called.
    ///
    /// Usually, construction of a [`PipelineStage`] is started using
    /// [`IntoPipelineStage`] trait, which is automatically derived for
    /// "producer" substages.
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    /// # init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Explicit construction with `PipelineStage::new()`
    /// PipelineStage::new(out_queue.pop(width))
    ///     .copied()
    ///     .map(|x| x + 1)
    ///     .substage(in_queue.push())
    ///     .execute();
    /// # in_queue.finish_cycle();
    /// # out_queue.finish_cycle();
    /// # assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3]);
    /// # assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
    ///
    /// // Construction using `IntoPipelineStage`
    /// out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .map(|x| x * 2)
    ///     .substage(in_queue.push())
    ///     .execute();
    /// # in_queue.finish_cycle();
    /// # out_queue.finish_cycle();
    /// # assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3, 6, 8]);
    /// # assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![]);
    /// ```
    pub fn new(producer: S) -> Self
    where
        S: Substage<In = ()>,
    {
        Self(producer)
    }

    /// Adds a new infallible [`Substage`] within the pipeline stage.
    ///
    /// The substages are applied sequentially to the elements processed by the
    /// pipeline stage in the order of their definition. For more information on
    /// the execution guarantees, see the [`PipelineStage::try_execute()`] method.
    ///
    /// For a fallible variant, see [`PipelineStage::fallible_substage()`].
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Outcome, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// struct MySubstage<'a> {
    ///     last: &'a mut u32,
    /// }
    ///
    /// impl Substage for MySubstage<'_> {
    ///     type In = u32;
    ///     type Out = String;
    ///     type Extra = u32;
    ///     type Err = !;
    ///
    ///     fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
    ///         Outcome::Ok(self.last.to_string(), input)
    ///     }
    ///
    ///     fn finish(&mut self, extra: Self::Extra) {
    ///         *self.last = extra;
    ///     }
    /// }
    ///
    /// # pub fn main() {
    /// let mut value = 0;
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and execute a pipeline stage
    /// out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .substage(MySubstage { last: &mut value })
    ///     .substage(in_queue.push())
    ///     .execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_eq!(value, 2);
    /// assert_eq!(in_queue.iter().map(String::as_str).collect::<Vec<_>>(), vec!["0", "1"]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
    /// # }
    /// ```
    pub fn substage<R, T>(self, substage: R) -> PipelineStage<Compose<S, R>>
    where
        S: Substage<Out = T>,
        R: Substage<In = T, Err = !>,
    {
        PipelineStage(Compose::new(self.0, substage))
    }

    /// Adds a new fallible [`Substage`] within the pipeline.
    ///
    /// The substages are applied sequentially to the elements processed by the
    /// pipeline stage in the order of their definition. For more information on
    /// the execution guarantees, see the [`PipelineStage::try_execute()`] method.
    ///
    /// For an infallible variant, see [`PipelineStage::substage()`].
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Outcome, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// use std::assert_matches;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// struct MySubstage;
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    /// enum GeneralError {
    ///     TooBig(TooBigError),
    ///     Unknown
    /// }
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    /// struct TooBigError;
    ///
    /// impl From<TooBigError> for GeneralError {
    ///     fn from(value: TooBigError) -> Self {
    ///         Self::TooBig(value)
    ///     }
    /// }
    ///
    /// impl Substage for MySubstage {
    ///     type In = u32;
    ///     type Out = u32;
    ///     type Extra = ();
    ///     type Err = TooBigError;
    ///
    ///     fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
    ///         if input > 1 {
    ///             Outcome::Err(TooBigError)
    ///         } else {
    ///             Outcome::Ok(input, ())
    ///         }
    ///     }
    ///
    ///     fn finish(&mut self, extra: Self::Extra) {}
    /// }
    ///
    /// # pub fn main() {
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and try to execute a pipeline stage
    /// let result = out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .introduce_error::<GeneralError>()
    ///     // The substage's error can be a different type
    ///     // from the stage's error, but it has to be possible
    ///     // to convert the former into the latter.
    ///     .fallible_substage(MySubstage)
    ///     .substage(in_queue.push())
    ///     .try_execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_matches!(result, Result::Err(GeneralError::TooBig(TooBigError)));
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![1]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3, 4]);
    /// # }
    /// ```
    pub fn fallible_substage<R, T, E>(self, substage: R) -> PipelineStage<ComposeFallible<S, R>>
    where
        S: Substage<Out = T, Err = E>,
        R: Substage<In = T, Err: Into<E>>,
    {
        PipelineStage(ComposeFallible::new(self.0, substage))
    }

    /// Adds a new infallible [`Substage`] which transforms the elements from
    /// one type to another, similar to [`Iterator::map()`].
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and execute a pipeline stage
    /// out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .map(|x| *x * 2)
    ///     .substage(in_queue.push())
    ///     .execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![2, 4]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
    /// ```
    pub fn map<T, U, F>(self, f: F) -> PipelineStage<Map<S, F>>
    where
        S: Substage<Out = T>,
        F: Fn(T) -> U,
    {
        PipelineStage(Map::new(self.0, f))
    }

    /// Adds a new infallible [`Substage`] which clones the elements,
    /// similar to [`Iterator::cloned()`].
    ///
    /// Use this when the previous substage yields references, and you need
    /// owned values for a downstream substage.
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(1).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [String::from("0"), String::from("1")]);
    ///
    /// // Build and execute a pipeline stage
    /// out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .cloned()
    ///     .substage(in_queue.push())
    ///     .execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_eq!(in_queue.iter().cloned().collect::<Vec<_>>(), vec!["0"]);
    /// assert_eq!(out_queue.iter().cloned().collect::<Vec<_>>(), vec!["1"]);
    /// ```
    pub fn cloned<'a, T>(self) -> PipelineStage<Cloned<S, T>>
    where
        S: Substage<Out = &'a T>,
        T: Clone + 'a,
    {
        self.map(Clone::clone)
    }

    /// Adds a new infallible [`Substage`] which copies the elements,
    /// similar to [`Iterator::copied()`].
    ///
    /// Use this when the previous substage yields references to `Copy` types,
    /// and you need owned values for a downstream substage.
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and execute a pipeline stage
    /// out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .substage(in_queue.push())
    ///     .execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
    /// ```
    pub fn copied<'a, T>(self) -> PipelineStage<Copied<S, T>>
    where
        S: Substage<Out = &'a T>,
        T: Copy + 'a,
    {
        self.map(|t| *t)
    }

    /// Makes an infallible pipeline stage fallible.
    ///
    /// This method is a helper function to convert the never type into an
    /// arbitrary error type `E`. This is useful when chaining an infallible
    /// producer (like a queue pop) with a fallible downstream substage via
    /// [`fallible_substage()`](PipelineStage::fallible_substage).
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Outcome, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// use std::assert_matches;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// struct MySubstage;
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    /// enum MyError {
    ///     TooBig,
    ///     Unknown,
    /// }
    ///
    /// impl Substage for MySubstage {
    ///     type In = u32;
    ///     type Out = u32;
    ///     type Extra = ();
    ///     type Err = MyError;
    ///
    ///     fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
    ///         if input > 1 {
    ///             Outcome::Err(MyError::TooBig)
    ///         } else {
    ///             Outcome::Ok(input, ())
    ///         }
    ///     }
    ///
    ///     fn finish(&mut self, extra: Self::Extra) {}
    /// }
    ///
    /// # pub fn main() {
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and try to execute a pipeline stage
    /// let result = out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     // We need to introduce the error before
    ///     // the first fallible substage
    ///     .introduce_error::<MyError>()
    ///     .fallible_substage(MySubstage)
    ///     .substage(in_queue.push())
    ///     .try_execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_matches!(result, Result::Err(MyError::TooBig));
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![1]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3, 4]);
    /// # }
    /// ```
    pub fn introduce_error<E>(self) -> PipelineStage<MapErr<S, fn(!) -> E>>
    where
        S: Substage<Err = !>,
    {
        self.map_err(|never| match never {})
    }

    /// Converts the pipeline stage's error to another type, similar to
    /// [`Result::map_err()`].
    ///
    /// Use this when the error type produced by a substage needs to be adapted
    /// to match the error type expected by a downstream substage.
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Outcome, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// struct MySubstage;
    /// enum MyError {
    ///     TooBig,
    ///     Unknown,
    /// }
    ///
    /// impl Substage for MySubstage {
    ///     type In = u32;
    ///     type Out = u32;
    ///     type Extra = ();
    ///     type Err = MyError;
    ///
    ///     fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
    ///         if input > 1 {
    ///             Outcome::Err(MyError::TooBig)
    ///         } else {
    ///             Outcome::Ok(input, ())
    ///         }
    ///     }
    ///
    ///     fn finish(&mut self, extra: Self::Extra) {}
    /// }
    ///
    /// # pub fn main() {
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and try to execute a pipeline stage
    /// let result = out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .introduce_error::<MyError>()
    ///     .fallible_substage(MySubstage)
    ///     .map_err(|err| match err {
    ///         MyError::TooBig => "too big",
    ///         MyError::Unknown => "unknown",
    ///     })
    ///     .substage(in_queue.push())
    ///     .try_execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_eq!(result, Result::Err("too big"));
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![1]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3, 4]);
    /// # }
    /// ```
    pub fn map_err<T, U, F>(self, f: F) -> PipelineStage<MapErr<S, F>>
    where
        S: Substage<Err = T>,
        F: Fn(T) -> U,
    {
        PipelineStage(MapErr::new(self.0, f))
    }

    /// Executes the pipeline stage, returning an error if one occurs.
    ///
    /// The execution proceeds by repeatedly trying to execute all substages.
    /// First, all substages apply their transformations in order of definition.
    /// If all of them succeed ([`Outcome::Ok`]), they are applied in reverse order.
    /// If at any point a substage stops ([`Outcome::Stop`]) or fails ([`Outcome::Err`]),
    /// the state from the current iteration is discarded without being applied,
    /// including all substages preceding the stopping/failing substage.
    /// A new iteration is only started if all substages succeed and are applied.
    ///
    /// # Returns
    ///
    /// - `Ok(())` if all substages completed without error.
    /// - `Err(e)` if any substage produced an error.
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Outcome, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// use std::assert_matches;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// struct MaxSubstage(u32);
    ///
    /// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    /// enum MyError {
    ///     TooBig,
    /// }
    ///
    /// impl Substage for MaxSubstage {
    ///     type In = u32;
    ///     type Out = u32;
    ///     type Extra = ();
    ///     type Err = MyError;
    ///
    ///     fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
    ///         if input > self.0 {
    ///             Outcome::Err(MyError::TooBig)
    ///         } else {
    ///             Outcome::Ok(input, ())
    ///         }
    ///     }
    ///
    ///     fn finish(&mut self, extra: Self::Extra) {}
    /// }
    ///
    /// # pub fn main() {
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    /// let max = 3;
    ///
    /// // Build and try to execute a pipeline stage
    /// let result = out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .introduce_error::<MyError>()
    ///     // The two elements that are inspected don't trigger
    ///     // the error, so the pipeline succeeds.
    ///     .fallible_substage(MaxSubstage(max))
    ///     .substage(in_queue.push())
    ///     .try_execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_matches!(result, Result::Ok(()), "pipeline should succeed");
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![1, 2]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
    ///
    /// // Build and try to execute a pipeline stage again
    /// let result = out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .introduce_error::<MyError>()
    ///     // This time 4 > max, so that iteration fails.
    ///     // The previous iteration (3) still succeeds and gets applied.
    ///     .fallible_substage(MaxSubstage(max))
    ///     .substage(in_queue.push())
    ///     .try_execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_matches!(result, Result::Err(MyError::TooBig));
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![4]);
    /// # }
    /// ```
    pub fn try_execute<E>(mut self) -> Result<(), E>
    where
        S: Substage<In = (), Out = (), Err = E>,
    {
        loop {
            match self.0.start(()) {
                Outcome::Ok((), extra) => self.0.finish(extra),
                Outcome::Stop => break Ok(()),
                Outcome::Err(err) => break Err(err),
            }
        }
    }

    /// Executes the pipeline stage without producing an error.
    ///
    /// This is a more restricted version of [`PipelineStage::try_execute()`],
    /// which cannot produce an error (the error type is `!`, the never type).
    /// Use this when you know the pipeline stage cannot fail.
    ///
    /// # Example
    ///
    /// ```
    /// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Substage, Sequential};
    /// use std::num::NonZeroUsize;
    /// # mod __private {
    /// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
    /// #     include!("queue/test_helpers.rs");
    /// # }
    /// # use __private::*;
    ///
    /// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
    /// let width = NonZeroUsize::new(2).unwrap();
    ///
    /// // The out-queue is populated
    /// init_queue_with(&mut out_queue, [1, 2, 3, 4]);
    ///
    /// // Build and execute a pipeline stage
    /// out_queue.pop(width)
    ///     .into_pipeline_stage()
    ///     .copied()
    ///     .map(|x| x + 1)
    ///     .substage(in_queue.push())
    ///     .execute();
    ///
    /// // Finish the clock cycle
    /// in_queue.finish_cycle();
    /// out_queue.finish_cycle();
    ///
    /// assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3]);
    /// assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
    /// ```
    #[inline(always)]
    pub fn execute(self)
    where
        S: Substage<In = (), Out = (), Err = !>,
    {
        let Ok(()) = self.try_execute();
    }
}

/// A converter which can start a new [`PipelineStage`](PipelineStage::new)
/// definition with `Self` as the producer.
///
/// This trait is automatically implemented for all "producer" substages
/// (i.e. implementing [`Substage<In = ()>`](Substage)). Use it to begin building a pipeline stage
/// from a producer substage (e.g., a queue pop operation).
///
/// # Example
///
/// ```
/// use ferisc::seq::{Queue, PipelineStage, IntoPipelineStage, Substage, Sequential};
/// use std::num::NonZeroUsize;
/// # mod __private {
/// #     use ferisc::seq::{Queue, IntoPipelineStage, Substage, Outcome, Sequential} ;
/// #     include!("queue/test_helpers.rs");
/// # }
/// # use __private::*;
///
/// let mut in_queue = Queue::new(NonZeroUsize::new(4).unwrap());
/// let mut out_queue = Queue::new(NonZeroUsize::new(4).unwrap());
/// let width = NonZeroUsize::new(2).unwrap();
/// # init_queue_with(&mut out_queue, [1, 2, 3, 4]);
///
/// out_queue.pop(width)
///     .into_pipeline_stage()
///     .copied()
///     .map(|x| x + 1)
///     .substage(in_queue.push())
///     .execute();
/// # in_queue.finish_cycle();
/// # out_queue.finish_cycle();
/// # assert_eq!(in_queue.iter().copied().collect::<Vec<_>>(), vec![2, 3]);
/// # assert_eq!(out_queue.iter().copied().collect::<Vec<_>>(), vec![3, 4]);
/// ```
pub trait IntoPipelineStage: Substage<In = ()> + Sized {
    /// Starts a new [`PipelineStage`](PipelineStage::new) definition with `self`
    /// as the producer.
    fn into_pipeline_stage(self) -> PipelineStage<Self>;
}

impl<S: Substage<In = ()>> IntoPipelineStage for S {
    fn into_pipeline_stage(self) -> PipelineStage<Self> {
        PipelineStage::new(self)
    }
}
