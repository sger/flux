use super::*;
use constraint::{CaptureWindow, IndexKey, WantedClassConstraint, WantedClassConstraintOrigin};

/// What indexing a collection of a known type needs and gives.
struct Indexed {
    /// The type its index must have.
    key: InferType,
    /// The types the element can have, which must all be the same one: there
    /// is more than one only for a tuple indexed by a number not known here.
    elements: Vec<InferType>,
}

/// What a type says of indexing a value of it.
enum Indexing {
    Collection(Indexed),
    /// A number, a function, a record and so on.
    NotACollection,
    /// Not known yet.
    Unknown,
}

impl Indexing {
    /// What `collection` says of indexing it by `key`.
    fn of(collection: &InferType, key: IndexKey) -> Self {
        let by_number = |elements| {
            Self::Collection(Indexed { key: InferType::Con(TypeConstructor::Int), elements })
        };
        match (collection, key) {
            (InferType::App(TypeConstructor::Array | TypeConstructor::List, args), _)
                if args.len() == 1 =>
            {
                by_number(args.clone())
            }
            (InferType::App(TypeConstructor::Map, args), _) if args.len() == 2 => {
                Self::Collection(Indexed { key: args[0].clone(), elements: vec![args[1].clone()] })
            }
            (InferType::Tuple(elements), IndexKey::Literal(index)) if index < elements.len() => {
                by_number(vec![elements[index].clone()])
            }
            (InferType::Tuple(elements), _) => by_number(elements.clone()),
            (InferType::Var(_) | InferType::HktApp(..) | InferType::Assoc(..), _) => Self::Unknown,
            _ => Self::NotACollection,
        }
    }
}

impl<'a> InferCtx<'a> {
    /// Infer `left[index]`, an `Option` of the collection's element type.
    ///
    /// A collection whose type isn't known yet raises an index predicate,
    /// which is solved once it is.
    pub(super) fn infer_index_expression(
        &mut self,
        left: &Expression,
        index: &Expression,
        span: Span,
    ) -> InferType {
        let left_ty = self.infer_expression(left);
        let index_ty = self.infer_expression(index);
        let collection = self.settled_type(&left_ty);
        let key = match index {
            Expression::Integer { value, .. } => {
                usize::try_from(*value).map_or(IndexKey::Computed, IndexKey::Literal)
            }
            _ => IndexKey::Computed,
        };
        let element = match Indexing::of(&collection, key) {
            Indexing::Collection(indexed) => {
                if indexed.key == InferType::Con(TypeConstructor::Int) {
                    // The compiler reports an index that is no `Int`, and says
                    // which collections take one.
                    self.unify_silent(&indexed.key, &index_ty);
                } else {
                    self.unify_reporting(&indexed.key, &index_ty, index.span());
                }
                self.join_elements(&indexed.elements, index.span())
            }
            // The compiler reports a value of a fully known type.
            Indexing::NotACollection if collection.is_concrete() => self.env.alloc_infer_type_var(),
            // So has a name that isn't bound.
            Indexing::Unknown if self.is_unbound_name(left) => self.alloc_fallback_var(),
            // @KI-321: nothing will say more of the result of an old builtin.
            // The compiler warns about it where it is called.
            Indexing::Unknown if self.is_untyped(&collection) => {
                self.records.accepted_mismatches.insert(span);
                let element = self.env.alloc_infer_type_var();
                self.mark_untyped(&element);
                element
            }
            _ => self.emit_index_predicate(&collection, &index_ty, key, span),
        };
        InferType::App(TypeConstructor::Option, vec![element])
    }

    /// The one type all of `elements` have.
    fn join_elements(&mut self, elements: &[InferType], span: Span) -> InferType {
        let Some((first, rest)) = elements.split_first() else {
            return self.env.alloc_infer_type_var();
        };
        rest.iter().fold(first.clone(), |joined, ty| self.unify_reporting(&joined, ty, span))
    }

    /// Record that `collection` can be indexed by an `index_ty`, and return its
    /// element's type.
    fn emit_index_predicate(
        &mut self,
        collection: &InferType,
        index_ty: &InferType,
        key: IndexKey,
        span: Span,
    ) -> InferType {
        let name = self.interner.lookup(crate::types::class_id::INDEX_PREDICATE_NAME);
        let (Some(module), Some(name)) = (self.field_predicate_module, name) else {
            return self.alloc_fallback_var();
        };
        let element = self.env.alloc_infer_type_var();
        self.emit_class_constraint_args_for_id(
            crate::types::class_id::ClassId::new(module, name),
            name,
            vec![collection.clone(), index_ty.clone(), element.clone()],
            span,
            WantedClassConstraintOrigin::Index(key),
        );
        element
    }

    /// Settle the element types of the collections raised since `window` opened
    /// that are known by now.
    ///
    /// This runs as soon as a call has been inferred, so that what follows it
    /// sees the element's type, and before a binding is generalized. It reports
    /// nothing and keeps the predicates: [`Self::discharge_index_predicate`]
    /// says what is wrong with one.
    pub(in crate::ast::type_infer) fn solve_index_predicates(&mut self, window: CaptureWindow) {
        self.detach_untyped_elements(window);
        let pending: Vec<(Vec<InferType>, IndexKey)> = self.class_constraints.simple
            [window.simple..]
            .iter()
            .filter_map(|c| Some((c.type_args.clone(), c.index_key()?)))
            .collect();
        let mut unsolved: Vec<_> = pending.iter().collect();
        // One element can be the next one's collection, as in `rows[0]` and
        // `row[0]`.
        loop {
            let before = unsolved.len();
            unsolved.retain(|(args, key)| {
                let collection = self.settled_type(&args[0]);
                match Indexing::of(&collection, *key) {
                    Indexing::Collection(indexed) => {
                        self.unify_silent(&indexed.key, &args[1]);
                        for element in &indexed.elements {
                            self.unify_silent(element, &args[2]);
                        }
                        false
                    }
                    Indexing::NotACollection => false,
                    Indexing::Unknown => true,
                }
            });
            if unsolved.is_empty() || unsolved.len() == before {
                return;
            }
        }
    }

    /// Separate the element of each index into an old builtin's result from the
    /// predicate, which nothing will ever solve.
    ///
    /// @KI-321: a function that returned such an element as its `a` could then
    /// not be generic over `a`.
    fn detach_untyped_elements(&mut self, window: CaptureWindow) {
        if self.unchecked_vars.untyped.is_empty() {
            return;
        }
        for position in window.simple..self.class_constraints.simple.len() {
            let predicate = &self.class_constraints.simple[position];
            let (Some(key), [collection, _, element]) =
                (predicate.index_key(), predicate.type_args.as_slice())
            else {
                continue;
            };
            let (collection, element) = (self.settled_type(collection), element.clone());
            if matches!(Indexing::of(&collection, key), Indexing::Unknown)
                && self.is_untyped(&collection)
                && !self.is_untyped(&element)
            {
                self.mark_untyped(&element);
                let detached = self.env.alloc_infer_type_var();
                self.mark_untyped(&detached);
                self.class_constraints.simple[position].type_args[2] = detached;
            }
        }
    }

    /// Check one index predicate once every type is settled.
    pub(in crate::ast::type_infer) fn discharge_index_predicate(
        &mut self,
        constraint: &WantedClassConstraint,
        key: IndexKey,
    ) {
        let [collection, index_ty, element] = constraint.type_args.as_slice() else {
            return;
        };
        let collection = self.settled_type(collection);
        match Indexing::of(&collection, key) {
            Indexing::Collection(indexed) => {
                if !self.same_after_unifying(&indexed.key, index_ty) {
                    let collection = self.display_type(&collection);
                    let expected = self.display_type(&indexed.key);
                    let actual = self.display_type(&index_ty.apply_type_subst(&self.subst));
                    self.report_invalid_indexing(
                        constraint.span,
                        format!(
                            "`{collection}` takes an index of type `{expected}`, but this one \
                             is of type `{actual}`."
                        ),
                    );
                }
                let joined = self.join_elements(&indexed.elements, constraint.span);
                self.unify_reporting(element, &joined, constraint.span);
            }
            Indexing::NotACollection => {
                let collection = self.display_type(&collection);
                self.report_invalid_indexing(
                    constraint.span,
                    format!("This indexes a value of type `{collection}`, which is no collection."),
                );
            }
            // @KI-321: the same, of a helper that was given such a result.
            Indexing::Unknown if self.is_untyped(&collection) => {
                self.records.accepted_mismatches.insert(constraint.span);
            }
            Indexing::Unknown => self.report_invalid_indexing(
                constraint.span,
                "Cannot tell which type this indexes, so its elements have no type.".to_string(),
            ),
        }
    }

    /// Unify two types, and say whether they are one type now.
    fn same_after_unifying(&mut self, expected: &InferType, actual: &InferType) -> bool {
        self.unify_silent(expected, actual);
        expected.apply_type_subst(&self.subst) == actual.apply_type_subst(&self.subst)
    }

    /// Report an `E494` that says `message`.
    fn report_invalid_indexing(&mut self, span: Span, message: String) {
        self.errors.push(
            diagnostic_for(&crate::diagnostics::compiler_errors::INVALID_INDEXING)
                .with_file(self.file_path.clone())
                .with_span(span)
                .with_message(message)
                .with_hint_text(
                    "Arrays, lists and tuples are indexed by an `Int`, and a map by one of its \
                     keys.",
                ),
        );
    }
}
