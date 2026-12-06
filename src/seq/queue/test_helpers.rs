#[allow(unused)]
pub(super) struct Producer<I>(pub I);

impl<I: Iterator> Substage for Producer<I> {
    type In = ();
    type Out = I::Item;
    type Extra = ();
    type Err = !;
    fn start(&mut self, (): Self::In) -> Outcome<Self::Out, Self::Extra, Self::Err> {
        self.0.next().into()
    }
    fn finish(&mut self, (): Self::Extra) {}
}

#[allow(unused)]
pub(super) fn init_queue_with<T, I: IntoIterator<Item = T>>(queue: &mut Queue<T>, items: I) {
    Producer(items.into_iter())
        .into_pipeline_stage()
        .substage(queue.push())
        .execute();

    Sequential::finish_cycle(queue);
}
