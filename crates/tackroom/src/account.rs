#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub email: Option<String>,
    pub plan: Option<String>,
}

impl Account {
    pub(crate) fn of(email: Option<&str>, plan: Option<&str>) -> Option<Self> {
        let email = email.filter(|email| !email.is_empty()).map(str::to_owned);
        let plan = plan.filter(|plan| !plan.is_empty()).map(str::to_owned);

        (email.is_some() || plan.is_some()).then_some(Account { email, plan })
    }
}
