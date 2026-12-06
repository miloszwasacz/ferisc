#[cfg_attr(not(doc), allow(unused_imports))]
use super::{
    super::queue::{self, Queue},
    PipelineStage,
};

/// A definition of a transformation a circuit applies as part of a [`PipelineStage`].
///
/// A pipeline stage within a core involves passing data from one storage unit,
/// through a circuit which performs some operation that transforms the data,
/// into another storage unit. The storage can be temporary (e.g. a pipeline
/// register or a queue) or permanent (e.g. RAM). As an example, the DECODE stage
/// of a CPU might be defined as:
///
/// 1. Pop undecoded instructions from a pipeline register or a queue.
/// 2. Convert the binary representation into microcode.
/// 3. Save the microcode in the next pipeline register or queue.
///
/// # Implementation
///
/// This trait can be viewed as a transaction, which might be either committed
/// or aborted. First, the [`start()`](Self::start) method defines the transformation:
/// it takes in an [input](Self::In) and returns one of three [outcomes](Outcome):
///
/// - The input has been [successfully](Outcome::Ok) transformed, producing
///   some [output](Self::Out) and [extra metadata](Self::Extra).
/// - The operation failed due to normal limitations of the circuit
///   (e.g. a queue is full), signaling that the processing should [stop](Outcome::Stop).
/// - The circuit cannot handle the input, producing an [error](Outcome::Error),
///   which usually results in stopping the simulation.
///
/// Secondly, the [`finish()`](Self::finish) method defines how the transaction
/// is committed. It takes in the metadata that was returned from a successful
/// call to `start()`. This function is only called if all subsequent substages
/// of the pipeline stage succeed as well; importantly, if any subsequent substage
/// stops or produces an error, outputs and metadata from all previous substages
/// get discarded, an all substages get dropped, meaning that no further calls
/// to `start()` or `finish()` can be made.
///
/// <div class="warning">
///
/// Methods defined by this trait should **NEVER** be called directly. They are
/// designed as part of the API provided by [`PipelineStage`], which properly
/// handles combining substages, passing metadata around, reporting errors, and
/// cleaning up if an "iteration" (see below) is aborted.
///
/// </div>
///
/// ## Superscalar pipelines
///
/// This trait was designed to abstract away the difficulties of dealing with
/// superscalar pipelines. Regardless of whether the circuit is superscalar,
/// the input, that `start()` takes, is a single item in the stream
/// (e.g. a single instruction). Processing of this single item by the pipeline
/// stage is called an "iteration". An iteration is only successful if all its
/// substages are successful. A new iteration is only started if the previous
/// iteration finished completely and successfully. As an example, say we have
/// a pipeline stage that consists of two substages. The first one can process 3
/// items in a single cycle, while the second one can process 4. Say the first 3
/// iterations succeed without any issues. On the 4th iteration, the first
/// substage will [stop](Outcome::Stop), aborting this iteration, even though
/// the second substage could still process one more item.
///
/// # Examples
///
/// For reference implementations of this trait, see [`queue::Push`] and [`queue::Pop`].
/// Additionally, [`PipelineStage::substage()`] and [`PipelineStage::fallible_substage()`]
/// provide how an implementation of this trait can be later used to define
/// a part of a pipeline stage.
pub trait Substage {
    /// The input to the transformation.
    type In;
    /// The output of the transformation.
    type Out;
    /// The metadata carried over from the [transformation](Self::start)
    /// to the [application](Self::finish) of the substage after a successful
    /// iteration.
    type Extra;
    /// The error that can occur during this substage.
    ///
    /// If a transformation is infallible, use `!`, the never type.
    type Err;

    /// Tries to apply the circuit-defined transformation to the input.
    ///
    /// If the transformation was successful, the output is returned along with
    /// some additional metadata which will be passed back to the substage if
    /// the whole iteration succeeds.
    ///
    /// <div class="warning">
    ///
    /// This method should **NEVER** be called directly. It is designed
    /// as part of the API provided by [`PipelineStage`], which properly handles
    /// combining substages, passing metadata around, reporting errors, and
    /// cleaning up if an iteration is aborted.
    ///
    /// </div>
    ///
    /// # Mutability
    ///
    /// Even though this method borrows `self` mutably, the internal state
    /// should not be modified in a way that cannot be aborted if the iteration
    /// stops or fails in a later substage. However, it is fine to change state
    /// which does not modify the underlying circuit, e.g. advance an iterator
    /// over a buffer. More importantly, if an iteration fails at any point,
    /// no calls to [`finish()`](Self::finish) are made for that iteration
    /// and the substage is dropped, preventing it from being reused.
    fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err>;

    /// Finalizes the current iteration, updating internal state of the substage.
    ///
    /// <div class="warning">
    ///
    /// This method should **NEVER** be called directly. It is designed
    /// as part of the API provided by [`PipelineStage`], which properly handles
    /// combining substages, passing metadata around, reporting errors, and
    /// cleaning up if an iteration is aborted.
    ///
    /// </div>
    fn finish(&mut self, extra: Self::Extra);
}

/// The result of a transformation applied by a [`Substage`].
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Outcome<O, M, E = !> {
    /// The transformation performed by the substage finished without issue.
    ///
    /// The first element is the transformed output value;
    /// the second one is the metadata that will be passed to the substage's
    /// [finish](Substage::finish) method after a successful iteration.
    Ok(O, M),
    /// The iteration is stopped due to limitations of the circuit
    /// (e.g. the capacity of a queue has been reached).
    Stop,
    /// An error occurred during a pipeline substage, stopping the execution.
    Err(E),
}

impl<O, M, E> Outcome<O, M, E> {
    /// Changes the type of the output value carried by the [`Outcome`],
    /// similar to [`Result::map()`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ferisc::seq::Outcome;
    ///
    /// let f = |x: u32| x.to_string();
    /// assert_eq!(
    ///     Outcome::<u32, &'static str>::Ok(1, "hello").map(f),
    ///     Outcome::<String, &'static str>::Ok(String::from("1"), "hello"),
    /// );
    /// assert_eq!(
    ///     Outcome::<u32, &'static str>::Stop.map(f),
    ///     Outcome::<String, &'static str>::Stop,
    /// );
    /// assert_eq!(
    ///     Outcome::<u32, &'static str, &'static str>::Err("failure").map(f),
    ///     Outcome::<String, &'static str, &'static str>::Err("failure"),
    /// );
    /// ```
    #[inline]
    pub fn map<T>(self, f: impl FnOnce(O) -> T) -> Outcome<T, M, E> {
        match self {
            Outcome::Ok(ok, meta) => Outcome::Ok(f(ok), meta),
            Outcome::Stop => Outcome::Stop,
            Outcome::Err(err) => Outcome::Err(err),
        }
    }

    /// Changes the type of metadata carried by the [`Outcome`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ferisc::seq::Outcome;
    ///
    /// let f = |x: u32| x.to_string();
    /// assert_eq!(
    ///     Outcome::<&'static str, u32>::Ok("hello", 1).map_meta(f),
    ///     Outcome::<&'static str, String>::Ok("hello", String::from("1")),
    /// );
    /// assert_eq!(
    ///     Outcome::<&'static str, u32>::Stop.map_meta(f),
    ///     Outcome::<&'static str, String>::Stop,
    /// );
    /// assert_eq!(
    ///     Outcome::<&'static str, u32, &'static str>::Err("failure").map_meta(f),
    ///     Outcome::<&'static str, String, &'static str>::Err("failure"),
    /// );
    /// ```
    #[inline]
    pub fn map_meta<T>(self, f: impl FnOnce(M) -> T) -> Outcome<O, T, E> {
        match self {
            Outcome::Ok(ok, meta) => Outcome::Ok(ok, f(meta)),
            Outcome::Stop => Outcome::Stop,
            Outcome::Err(err) => Outcome::Err(err),
        }
    }

    /// Changes the type of error carried by the [`Outcome`],
    /// similar to [`Result::map_err()`].
    ///
    /// # Examples
    ///
    /// ```
    /// use ferisc::seq::Outcome;
    ///
    /// let f = |x: u32| x.to_string();
    /// assert_eq!(
    ///     Outcome::<u32, &'static str, u32>::Ok(1, "hello").map_err(f),
    ///     Outcome::<u32, &'static str, String>::Ok(1, "hello"),
    /// );
    /// assert_eq!(
    ///     Outcome::<u32, &'static str, u32>::Stop.map_err(f),
    ///     Outcome::<u32, &'static str, String>::Stop,
    /// );
    /// assert_eq!(
    ///     Outcome::<u32, &'static str, u32>::Err(2).map_err(f),
    ///     Outcome::<u32, &'static str, String>::Err(String::from("2")),
    /// );
    /// ```
    #[inline]
    pub fn map_err<T>(self, f: impl FnOnce(E) -> T) -> Outcome<O, M, T> {
        match self {
            Outcome::Ok(ok, meta) => Outcome::Ok(ok, meta),
            Outcome::Stop => Outcome::Stop,
            Outcome::Err(err) => Outcome::Err(f(err)),
        }
    }
}

impl From<()> for Outcome<(), ()> {
    fn from((): ()) -> Self {
        Outcome::Ok((), ())
    }
}

impl<T, M: From<()>> From<Option<T>> for Outcome<T, M> {
    fn from(value: Option<T>) -> Self {
        match value {
            Some(out) => Outcome::Ok(out, From::from(())),
            None => Outcome::Stop,
        }
    }
}

impl<T, E> From<Result<T, E>> for Outcome<T, (), E> {
    fn from(value: Result<T, E>) -> Self {
        match value {
            Ok(out) => Self::Ok(out, ()),
            Err(err) => Self::Err(err),
        }
    }
}

/// A pipeline [`Substage`] which sequentially composes two other substages.
///
/// The [transformation](Substage::start) is done left-to-right,
/// and [application](Substage::finish) is done right-to-left.
///
/// For example usage, see [`PipelineStage::substage()`].
pub struct Compose<L, R>(L, R);

impl<L, R> Compose<L, R> {
    /// Sequentially composes two [substages](Substage).
    pub fn new<T>(left: L, right: R) -> Self
    where
        L: Substage<Out = T>,
        R: Substage<In = T, Err = !>,
    {
        Self(left, right)
    }
}

impl<L, R, T> Substage for Compose<L, R>
where
    L: Substage<Out = T>,
    R: Substage<In = T, Err = !>,
{
    type In = L::In;
    type Out = R::Out;
    type Extra = (L::Extra, R::Extra);
    type Err = L::Err;

    fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
        match self.0.start(input) {
            Outcome::Ok(value, left) => match self.1.start(value) {
                Outcome::Ok(output, right) => Outcome::Ok(output, (left, right)),
                Outcome::Stop => Outcome::Stop,
            },
            Outcome::Stop => Outcome::Stop,
            Outcome::Err(err) => Outcome::Err(err),
        }
    }

    fn finish(&mut self, extra: Self::Extra) {
        self.1.finish(extra.1);
        self.0.finish(extra.0);
    }
}

/// A pipeline [`Substage`] which sequentially composes two other fallible substages.
///
/// The [transformation](Substage::start) is done left-to-right,
/// and [application](Substage::finish) is done right-to-left.
///
/// For example usage, see [`PipelineStage::fallible_substage()`].
pub struct ComposeFallible<L, R>(L, R);

impl<L, R> ComposeFallible<L, R> {
    /// Sequentially composes two [fallible substages](Substage).
    pub fn new<T, E>(left: L, right: R) -> Self
    where
        L: Substage<Out = T, Err = E>,
        R: Substage<In = T, Err: Into<E>>,
    {
        Self(left, right)
    }
}

impl<L, R, T, E> Substage for ComposeFallible<L, R>
where
    L: Substage<Out = T, Err = E>,
    R: Substage<In = T, Err: Into<E>>,
{
    type In = L::In;
    type Out = R::Out;
    type Extra = (L::Extra, R::Extra);
    type Err = E;

    fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
        match self.0.start(input) {
            Outcome::Ok(value, left) => match self.1.start(value) {
                Outcome::Ok(output, right) => Outcome::Ok(output, (left, right)),
                Outcome::Stop => Outcome::Stop,
                Outcome::Err(err) => Outcome::Err(err.into()),
            },
            Outcome::Stop => Outcome::Stop,
            Outcome::Err(err) => Outcome::Err(err),
        }
    }

    fn finish(&mut self, extra: Self::Extra) {
        self.1.finish(extra.1);
        self.0.finish(extra.0);
    }
}

/// A wrapper around a [`Substage`] which changes its output type.
///
/// For usage examples, see [`PipelineStage::map()`].
pub struct Map<S, F>(S, F);

impl<S, F> Map<S, F> {
    /// Wraps a [`Substage`] with an infallible stateless transformation.
    ///
    /// The function `f` is applied to the wrapped substage `S`. Note that since
    /// `F: Fn(T) -> U`, no captured outside state can be modified without
    /// interior mutability.
    pub fn new<T, U>(substage: S, f: F) -> Self
    where
        S: Substage<Out = T>,
        F: Fn(T) -> U,
    {
        Self(substage, f)
    }
}

impl<S, F, T, U> Substage for Map<S, F>
where
    S: Substage<Out = T>,
    F: Fn(T) -> U,
{
    type In = S::In;
    type Out = U;
    type Extra = S::Extra;
    type Err = S::Err;

    #[inline(always)]
    fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
        self.0.start(input).map(&self.1)
    }

    #[inline(always)]
    fn finish(&mut self, extra: Self::Extra) {
        self.0.finish(extra)
    }
}

/// A wrapper around a [`Substage`] which changes its error type.
///
/// For usage examples, see [`PipelineStage::map_err()`].
pub struct MapErr<S, F>(S, F);

impl<S, F> MapErr<S, F> {
    /// Wraps a [`Substage`] with a transformation for its error.
    ///
    /// The function `f` is applied to the wrapped substage `S`. Note that since
    /// `F: Fn(T) -> U`, no captured outside state can be modified without
    /// interior mutability.
    pub fn new<T, U>(substage: S, f: F) -> Self
    where
        S: Substage<Err = T>,
        F: Fn(T) -> U,
    {
        Self(substage, f)
    }
}

impl<S, F, T, U> Substage for MapErr<S, F>
where
    S: Substage<Err = T>,
    F: Fn(T) -> U,
{
    type In = S::In;
    type Out = S::Out;
    type Extra = S::Extra;
    type Err = U;

    #[inline(always)]
    fn start(&mut self, input: Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
        self.0.start(input).map_err(&self.1)
    }

    #[inline(always)]
    fn finish(&mut self, extra: Self::Extra) {
        self.0.finish(extra)
    }
}

/// A [mapping](Map) which clones the output of the wrapped [`Substage`].
pub type Cloned<S, T> = Map<S, fn(&T) -> T>;

/// A [mapping](Map) which copies the output of the wrapped [`Substage`].
pub type Copied<S, T> = Cloned<S, T>;
