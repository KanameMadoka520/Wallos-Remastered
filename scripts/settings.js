const deleteSvgContent = `
<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 48 48" id="Recycle-Bin-2--Streamline-Plump.svg" height="48" width="48">
  <g id="recycle-bin-2--remove-delete-empty-bin-trash-garbage">
    <path id="Union" class="accent-color" d="M43.318 15.934a1.5 1.5 0 0 0 -1.618 -1.591c-3.016 0.246 -8.46 0.52 -17.721 0.52 -9.215 0 -14.65 -0.271 -17.675 -0.516a1.5 1.5 0 0 0 -1.618 1.59c0.888 13.84 1.74 21.07 2.253 24.547 0.332 2.252 1.85 4.217 4.226 4.788 2.445 0.588 6.55 1.227 12.837 1.227 6.286 0 10.392 -0.64 12.837 -1.227 2.375 -0.57 3.894 -2.536 4.226 -4.788 0.513 -3.477 1.365 -10.708 2.253 -24.55Z" stroke-width="1"/>
    <path id="Union_2" class="main-color" d="M23.37 1a8 8 0 0 0 -7.034 4.188c-3.411 0.072 -6 0.182 -7.814 0.282 -2.312 0.127 -4.692 1.242 -5.7 3.605 -0.244 0.57 -0.475 1.212 -0.663 1.919 -0.68 2.548 1.302 4.622 3.657 4.822 3.057 0.258 8.614 0.548 18.161 0.548 9.549 0 15.106 -0.29 18.162 -0.549 2.374 -0.2 4.291 -2.261 3.751 -4.785a16.68 16.68 0 0 0 -0.294 -1.167c-0.824 -2.831 -3.517 -4.277 -6.188 -4.411a260.66 260.66 0 0 0 -7.744 -0.264A8 8 0 0 0 24.631 1H23.37Z" stroke-width="1"/>
    <path id="Vector_831_Stroke" class="main-color" fill-rule="evenodd" d="M17.8 23.01a2 2 0 0 1 2.19 1.791l1 10a2 2 0 0 1 -3.98 0.398l-1 -10a2 2 0 0 1 1.79 -2.189Z" clip-rule="evenodd" stroke-width="1"/>
    <path id="Vector_832_Stroke" class="main-color" fill-rule="evenodd" d="M30.2 23.01a2 2 0 0 0 -2.19 1.791l-1 10a2 2 0 0 0 3.98 0.398l1 -10a2 2 0 0 0 -1.79 -2.189Z" clip-rule="evenodd" stroke-width="1"/>
  </g>
</svg>
`;

const editSvgContent = `<svg xmlns="http://www.w3.org/2000/svg" fill="none" viewBox="0 0 48 48" id="File-Check-Alternate--Streamline-Plump.svg" height="48" width="48">
  <g id="file-check-alternate--file-common-check">
    <path id="Subtract" class="accent-color" d="M13.582 2.137C16.326 1.823 20.685 1.5 27 1.5a165 165 0 0 1 5.13 0.077 1.5 1.5 0 0 1 0.4 0.068c1.098 0.343 4.029 1.564 8.123 5.578 3.862 3.787 5.195 6.563 5.63 7.781a1.5 1.5 0 0 1 0.087 0.45c0.08 2.153 0.13 4.655 0.13 7.546 0 7.57 -0.343 12.478 -0.669 15.432 -0.32 2.9 -2.518 5.1 -5.413 5.431 -2.744 0.314 -7.103 0.637 -13.418 0.637 -1.044 0 -2.035 -0.009 -2.974 -0.025A14.458 14.458 0 0 0 28.5 34c0 -8.008 -6.492 -14.5 -14.5 -14.5a14.44 14.44 0 0 0 -6.492 1.531c0.053 -6.464 0.364 -10.773 0.66 -13.463 0.32 -2.9 2.519 -5.1 5.414 -5.431Z" stroke-width="1"></path>
    <path id="Intersect" class="main-color" d="M46.348 15.25c-2.42 -0.001 -6.57 -0.04 -8.948 -0.268 -2.598 -0.249 -4.641 -2.321 -4.896 -4.975 -0.214 -2.233 -0.253 -5.99 -0.254 -8.421 0.095 0.01 0.188 0.03 0.28 0.059 1.098 0.343 4.029 1.564 8.123 5.578 3.862 3.787 5.195 6.563 5.63 7.781 0.029 0.08 0.05 0.163 0.065 0.246Z" stroke-width="1"></path>
    <path id="Subtract_2" class="main-color" fill-rule="evenodd" d="M14 46c6.627 0 12 -5.373 12 -12s-5.373 -12 -12 -12S2 27.373 2 34s5.373 12 12 12Z" clip-rule="evenodd" stroke-width="1"></path>
    <path id="Subtract_3" class="accent-color" fill-rule="evenodd" d="M20.611 31.185a2 2 0 1 0 -3.222 -2.37l-4.413 6.002L10.5 32.01a2 2 0 0 0 -3 2.647l4.118 4.666a2 2 0 0 0 3.111 -0.138l5.882 -8Z" clip-rule="evenodd" stroke-width="1"></path>
  </g>
</svg>`;

document.querySelector('#budget_period_type')?.addEventListener('change', event => {
  document.getElementById('second-day-field').hidden = event.target.value !== 'semimonthly';
});

function saveBudget() {
  const button = document.getElementById("saveBudget");
  button.disabled = true;

  const budget = document.getElementById("budget").value;
  const yearlyBudgetInput = document.getElementById("yearly_budget");
  const yearlyBudget = yearlyBudgetInput ? yearlyBudgetInput.value : 0;
  const periodBudgetInput = document.getElementById("period_budget");
  const periodTypeInput = document.getElementById("budget_period_type");
  const periodAnchorInput = document.getElementById("budget_period_anchor_date");

  window.WallosApi.postJson('endpoints/user/budget.php', {
    budget: budget,
    yearly_budget: yearlyBudget,
    period_budget: periodBudgetInput ? periodBudgetInput.value : 0,
    budget_period_type: periodTypeInput ? periodTypeInput.value : 'monthly',
    budget_period_anchor_date: periodAnchorInput ? periodAnchorInput.value : '',
    budget_period_second_day: document.getElementById('budget_period_second_day')?.value || 16,
    use_custom_period: !!document.getElementById('use_custom_period')?.checked,
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(window.WallosApi.getErrorMessage(error, translate('unknown_error')));
    })
    .finally(() => {
      button.disabled = false;
    });
}

function getSettingsRequestErrorMessage(error, fallbackMessage = null) {
  return window.WallosApi?.getErrorMessage?.(error, fallbackMessage || translate("unknown_error"))
    || fallbackMessage
    || translate("unknown_error");
}

function settingsPostForm(url, payload = {}, options = {}) {
  return window.WallosApi.postForm(url, payload, {
    fallbackErrorMessage: options.fallbackErrorMessage || translate("unknown_error"),
    ...options,
  });
}

function settingsPostJson(url, payload = {}, options = {}) {
  return window.WallosApi.postJson(url, payload, {
    fallbackErrorMessage: options.fallbackErrorMessage || translate("unknown_error"),
    ...options,
  });
}

function settingsGetJson(url, options = {}) {
  return window.WallosApi.getJson(url, {
    includeCsrf: false,
    fallbackErrorMessage: options.fallbackErrorMessage || translate("unknown_error"),
    ...options,
  });
}


function addMemberButton(memberId) {
  const addButton = document.getElementById("addMember");
  addButton.disabled = true;

  settingsPostForm("endpoints/household/household.php", { action: "add" }, {
    fallbackErrorMessage: translate("failed_add_member"),
  })
    .then(responseData => {
      if (responseData.success) {
        const newMemberId = responseData.householdId;
        const container = document.getElementById("householdMembers");

        const div = document.createElement("div");
        div.className = "form-group-inline";
        div.dataset.memberid = newMemberId;

        const input = document.createElement("input");
        input.type = "text";
        input.placeholder = translate("member");
        input.name = "member";
        input.value = translate("member");

        const emailInput = document.createElement("input");
        emailInput.type = "text";
        emailInput.placeholder = translate("email");
        emailInput.name = "email";
        emailInput.value = "";

        const editLink = document.createElement("button");
        editLink.className = "image-button medium";
        editLink.name = "save";
        editLink.onclick = () => editMember(newMemberId);
        editLink.innerHTML = editSvgContent;
        editLink.title = translate("save_member");

        const deleteLink = document.createElement("button");
        deleteLink.className = "image-button medium";
        deleteLink.name = "delete";
        deleteLink.onclick = () => removeMember(newMemberId);
        deleteLink.innerHTML = deleteSvgContent;
        deleteLink.title = translate("delete_member");

        div.appendChild(input);
        div.appendChild(emailInput);
        div.appendChild(editLink);
        div.appendChild(deleteLink);

        container.appendChild(div);
      } else {
        showErrorMessage(responseData.message || translate("failed_add_member"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_add_member")));
    })
    .finally(() => {
      addButton.disabled = false;
    });
}

function removeMember(memberId) {
  settingsPostForm("endpoints/household/household.php", {
      action: "delete",
      memberId: memberId,
    }, {
      fallbackErrorMessage: translate("failed_remove_member"),
    })
    .then(responseData => {
      if (responseData.success) {
        const divToRemove = document.querySelector(`[data-memberid="${memberId}"]`);
        if (divToRemove) divToRemove.remove();
        showSuccessMessage(responseData.message);
      } else {
        showErrorMessage(responseData.message || translate("failed_remove_member"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_remove_member")));
    });
}


function editMember(memberId) {
  const saveButton = document.querySelector(`div[data-memberid="${memberId}"] button[name="save"]`);
  const memberNameElement = document.querySelector(`div[data-memberid="${memberId}"] input[name="member"]`);
  const memberEmailElement = document.querySelector(`div[data-memberid="${memberId}"] input[name="email"]`);

  if (!memberNameElement) return;

  saveButton.classList.add("disabled");
  saveButton.disabled = true;

  const memberName = memberNameElement.value;
  const memberEmail = memberEmailElement ? memberEmailElement.value : "";

  settingsPostForm("endpoints/household/household.php", {
      action: "edit",
      memberId: memberId,
      name: memberName,
      email: memberEmail,
    }, {
      fallbackErrorMessage: translate("failed_save_member"),
    })
    .then(responseData => {
      if (responseData.success) {
        showSuccessMessage(responseData.message);
      } else {
        showErrorMessage(responseData.message || translate("failed_save_member"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_save_member")));
    })
    .finally(() => {
      saveButton.classList.remove("disabled");
      saveButton.disabled = false;
    });
}


function addCategoryButton(categoryId) {
  const addButton = document.getElementById("addCategory");
  addButton.disabled = true;

  settingsPostForm('endpoints/categories/category.php', { action: 'add' }, {
    fallbackErrorMessage: translate('failed_add_category'),
  })
    .then(responseData => {
      if (responseData.success) {
        const newCategoryId = responseData.categoryId;
        const container = document.getElementById("categories");

        const row = document.createElement("div");
        row.className = "form-group-inline";
        row.dataset.categoryid = newCategoryId;

        const dragIcon = document.createElement("div");
        dragIcon.className = "drag-icon";

        const input = document.createElement("input");
        input.type = "text";
        input.placeholder = translate('category');
        input.name = "category";
        input.value = translate('category');

        const editLink = document.createElement("button");
        editLink.className = "image-button medium";
        editLink.name = "save";
        editLink.onclick = function () {
          editCategory(newCategoryId);
        };
        editLink.innerHTML = editSvgContent;
        editLink.title = translate('save_category');

        const deleteLink = document.createElement("button");
        deleteLink.className = "image-button medium";
        deleteLink.name = "delete";
        deleteLink.onclick = function () {
          removeCategory(newCategoryId);
        };
        deleteLink.innerHTML = deleteSvgContent;
        deleteLink.title = translate('delete_category');

        row.appendChild(dragIcon);
        row.appendChild(input);
        row.appendChild(editLink);
        row.appendChild(deleteLink);
        container.appendChild(row);
      } else {
        showErrorMessage(responseData.message);
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('failed_add_category')));
    })
    .finally(() => {
      addButton.disabled = false;
    });
}


function removeCategory(categoryId) {
  settingsPostForm('endpoints/categories/category.php', {
      action: 'delete',
      categoryId: categoryId,
    }, {
      fallbackErrorMessage: translate('failed_remove_category'),
    })
    .then(responseData => {
      if (responseData.success) {
        const divToRemove = document.querySelector(`[data-categoryid="${categoryId}"]`);
        if (divToRemove) divToRemove.remove();
        showSuccessMessage(responseData.message);
      } else {
        showErrorMessage(responseData.message || translate('failed_remove_category'));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('failed_remove_category')));
    });
}


function editCategory(categoryId) {
  const saveButton = document.querySelector(`div[data-categoryid="${categoryId}"] button[name="save"]`);
  const inputElement = document.querySelector(`div[data-categoryid="${categoryId}"] input[name="category"]`);

  if (!inputElement) return;

  saveButton.classList.add("disabled");
  saveButton.disabled = true;

  const categoryName = inputElement.value;

  settingsPostForm('endpoints/categories/category.php', {
      action: 'edit',
      categoryId: categoryId,
      name: categoryName,
    }, {
      fallbackErrorMessage: translate('failed_save_category'),
    })
    .then(responseData => {
      if (responseData.success) {
        showSuccessMessage(responseData.message);
      } else {
        showErrorMessage(responseData.message || translate('failed_save_category'));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('failed_save_category')));
    })
    .finally(() => {
      saveButton.classList.remove("disabled");
      saveButton.disabled = false;
    });
}


function addCurrencyButton(currencyId) {
  const addButton = document.getElementById("addCurrency");
  addButton.disabled = true;

  settingsPostForm('endpoints/currency/currency.php', { action: 'add' }, {
    fallbackErrorMessage: translate('failed_add_currency'),
  })
    .then(responseData => {
      if (responseData.success) {
        const newCurrencyId = responseData.currencyId;
        const container = document.getElementById("currencies");

        const div = document.createElement("div");
        div.className = "form-group-inline";
        div.dataset.currencyid = newCurrencyId;

        const inputSymbol = document.createElement("input");
        inputSymbol.type = "text";
        inputSymbol.placeholder = "$";
        inputSymbol.name = "symbol";
        inputSymbol.value = "$";
        inputSymbol.classList.add("short");

        const inputName = document.createElement("input");
        inputName.type = "text";
        inputName.placeholder = translate('currency');
        inputName.name = "currency";
        inputName.value = translate('currency');

        const inputCode = document.createElement("input");
        inputCode.type = "text";
        inputCode.placeholder = translate('currency_code');
        inputCode.name = "code";
        inputCode.value = "CODE";

        const editLink = document.createElement("button");
        editLink.className = "image-button medium";
        editLink.name = "save";
        editLink.onclick = function () {
          editCurrency(newCurrencyId);
        };
        editLink.innerHTML = editSvgContent;
        editLink.title = translate('save_currency');

        const deleteLink = document.createElement("button");
        deleteLink.className = "image-button medium";
        deleteLink.name = "delete";
        deleteLink.onclick = function () {
          removeCurrency(newCurrencyId);
        };
        deleteLink.innerHTML = deleteSvgContent;
        deleteLink.title = translate('delete_currency');

        div.appendChild(inputSymbol);
        div.appendChild(inputName);
        div.appendChild(inputCode);
        div.appendChild(editLink);
        div.appendChild(deleteLink);

        container.appendChild(div);
      } else {
        showErrorMessage(responseData.message || translate('failed_add_currency'));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('failed_add_currency')));
    })
    .finally(() => {
      addButton.disabled = false;
    });
}

function removeCurrency(currencyId) {
  settingsPostForm('endpoints/currency/currency.php', {
      action: 'delete',
      currencyId: currencyId,
    }, {
      fallbackErrorMessage: translate('failed_remove_currency'),
    })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
        const divToRemove = document.querySelector(`[data-currencyid="${currencyId}"]`);
        if (divToRemove) divToRemove.remove();
      } else {
        showErrorMessage(data.message || translate('failed_remove_currency'));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('failed_remove_currency')));
    });
}

function editCurrency(currencyId) {
  const saveButton = document.querySelector(`div[data-currencyid="${currencyId}"] button[name="save"]`);
  const inputSymbolElement = document.querySelector(`div[data-currencyid="${currencyId}"] input[name="symbol"]`);
  const inputNameElement = document.querySelector(`div[data-currencyid="${currencyId}"] input[name="currency"]`);
  const inputCodeElement = document.querySelector(`div[data-currencyid="${currencyId}"] input[name="code"]`);

  if (!inputNameElement) return;

  saveButton.classList.add("disabled");
  saveButton.disabled = true;

  const currencyName = inputNameElement.value;
  const currencySymbol = inputSymbolElement.value;
  const currencyCode = inputCodeElement.value;

  settingsPostForm('endpoints/currency/currency.php', {
      action: 'edit',
      currencyId: currencyId,
      name: currencyName,
      symbol: currencySymbol,
      code: currencyCode,
    }, {
      fallbackErrorMessage: translate('failed_save_currency'),
    })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message || translate('failed_save_currency'));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('failed_save_currency')));
    })
    .finally(() => {
      saveButton.classList.remove("disabled");
      saveButton.disabled = false;
    });
}

function togglePayment(paymentId) {
  const element = document.querySelector(`div[data-paymentid="${paymentId}"]`);

  if (element.dataset.inUse === "yes") {
    return showErrorMessage(translate("cant_disable_payment_in_use"));
  }

  const newEnabledState = element.dataset.enabled === "1" ? "0" : "1";
  const paymentMethodName = element.querySelector(".payment-name").innerText;

  settingsPostForm("endpoints/payments/toggle.php", {
      paymentId: paymentId,
      enabled: newEnabledState,
    }, {
      fallbackErrorMessage: translate("failed_save_payment_method"),
    })
    .then(data => {
      if (data.success) {
        element.dataset.enabled = newEnabledState;
        showSuccessMessage(`${paymentMethodName} ${data.message}`);
      } else {
        showErrorMessage(data.message || translate("failed_save_payment_method"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_save_payment_method")));
    });
}

document.body.addEventListener('click', function (e) {
  let targetElement = e.target;
  do {
    if (targetElement.classList && targetElement.classList.contains('payments-payment')) {
      let targetChild = e.target;
      do {
        if (targetChild.classList && (targetChild.classList.contains('payment-name') || targetChild.classList.contains('drag-icon'))) {
          return;
        }
        targetChild = targetChild.parentNode;
      } while (targetChild && targetChild !== targetElement);

      const paymentId = targetElement.dataset.paymentid;
      togglePayment(paymentId);
      return;
    }
    targetElement = targetElement.parentNode;
  } while (targetElement);
});

document.body.addEventListener('blur', function (e) {
  let targetElement = e.target;
  if (targetElement.classList && targetElement.classList.contains('payment-name')) {
    const paymentId = targetElement.closest('.payments-payment').dataset.paymentid;
    const newName = targetElement.textContent;
    renamePayment(paymentId, newName);
  }
}, true);

function renamePayment(paymentId, newName) {
  const name = newName.trim();
  if (!name) return;

  const formData = new FormData();
  formData.append("paymentId", paymentId);
  formData.append("name", name);

  settingsPostForm("endpoints/payments/rename.php", formData, {
    fallbackErrorMessage: translate("failed_save_payment_method"),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(`${newName} ${data.message}`);
      } else {
        showErrorMessage(data.message || translate("failed_save_payment_method"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_save_payment_method")));
    });
}


document.body.addEventListener('keypress', function (e) {
  let targetElement = e.target;
  if (targetElement.classList && targetElement.classList.contains('payment-name')) {
    if (e.key === 'Enter') {
      e.preventDefault();
      targetElement.blur();
    }
  }
});

function handleFileSelect(event) {
  const fileInput = event.target;
  const iconPreview = document.querySelector('.icon-preview');
  const iconImg = iconPreview.querySelector('img');
  const iconUrl = document.querySelector("#icon-url");
  iconUrl.value = "";

  if (fileInput.files && fileInput.files[0]) {
    const reader = new FileReader();

    reader.onload = function (e) {
      iconImg.src = e.target.result;
      iconImg.style.display = 'block';
    };

    reader.readAsDataURL(fileInput.files[0]);
  }
}

function setSearchButtonStatus() {

  const nameInput = document.querySelector("#paymentname");
  const hasSearchTerm = nameInput.value.trim().length > 0;
  const iconSearchButton = document.querySelector("#icon-search-button");
  if (hasSearchTerm) {
    iconSearchButton.classList.remove("disabled");
  } else {
    iconSearchButton.classList.add("disabled");
  }

}

function searchPaymentIcon() {
  const nameInput = document.querySelector("#paymentname");
  const searchTerm = nameInput.value.trim();
  if (searchTerm !== "") {
    const iconSearchPopup = document.querySelector("#icon-search-results");
    iconSearchPopup.classList.add("is-open");
    const imageSearchUrl = `endpoints/payments/search.php?search=${searchTerm}`;
    settingsGetJson(imageSearchUrl, {
      fallbackErrorMessage: translate('error_fetching_image_results'),
    })
      .then(data => {
        if (data.imageUrls) {
          displayImageResults(data.imageUrls);
        } else if (data.error) {
          console.error(data.error);
        }
      })
      .catch(error => {
        console.error(getSettingsRequestErrorMessage(error, translate('error_fetching_image_results')), error);
      });
  } else {
    nameInput.focus();
  }
}

function displayImageResults(imageSources) {
  const iconResults = document.querySelector("#icon-search-images");
  iconResults.innerHTML = "";

  imageSources.forEach(src => {
    const img = document.createElement("img");
    img.src = src;
    img.onclick = function () {
      selectWebIcon(src);
    };
    img.onerror = function () {
      this.parentNode.removeChild(this);
    };
    iconResults.appendChild(img);
  });
}

function selectWebIcon(url) {
  closeIconSearch();
  const iconPreview = document.querySelector("#form-icon");
  const iconUrl = document.querySelector("#icon-url");
  iconPreview.src = url;
  iconPreview.style.display = 'block';
  iconUrl.value = url;
}

function closeIconSearch() {
  const iconSearchPopup = document.querySelector("#icon-search-results");
  iconSearchPopup.classList.remove("is-open");
  const iconResults = document.querySelector("#icon-search-images");
  iconResults.innerHTML = "";
}

function resetFormIcon() {
  const iconPreview = document.querySelector("#form-icon");
  iconPreview.src = "";
  iconPreview.style.display = 'none';
}

function reloadPaymentMethods() {
  const paymentsContainer = document.querySelector("#payments-list");
  const paymentMethodsEndpoint = "endpoints/payments/get.php";

  window.WallosApi.getText(paymentMethodsEndpoint, {
    includeCsrf: false,
    requireOk: true,
    fallbackErrorMessage: translate("error"),
  })
    .then((data) => {
      paymentsContainer.innerHTML = data;
    })
    .catch((error) => {
      if (window.WallosApi?.isSessionFailureError?.(error)) {
        window.dispatchEvent(new CustomEvent("wallos:session-expired"));
        return;
      }

      showErrorMessage(window.WallosApi?.normalizeError?.(error, translate("error")) || translate("error"));
    });
}

function addPaymentMethod() {
  closeIconSearch();
  const addPaymentMethodEndpoint = "endpoints/payments/add.php";
  const paymentMethodForm = document.querySelector("#payments-form");
  const submitButton = document.querySelector("#add-payment-button");

  submitButton.disabled = true;
  const formData = new FormData(paymentMethodForm);
  formData.append("action", "add");

  settingsPostForm(addPaymentMethodEndpoint, formData, {
    fallbackErrorMessage: translate("failed_add_payment_method"),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
        paymentMethodForm.reset();
        resetFormIcon();
        reloadPaymentMethods();
      } else {
        showErrorMessage(data.message || translate("failed_add_payment_method"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_add_payment_method")));
    })
    .finally(() => {
      submitButton.disabled = false;
    });
}


function deletePaymentMethod(paymentId) {
  settingsPostJson(`endpoints/payments/delete.php?id=${paymentId}`, { id: paymentId }, {
    fallbackErrorMessage: translate("failed_remove_payment_method"),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
        var paymentToRemove = document.querySelector('.payments-payment[data-paymentid="' + paymentId + '"]');
        if (paymentToRemove) {
          paymentToRemove.remove();
        }
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch((error) => {
      console.error('Error:', error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_remove_payment_method")));
    });
}

function savePaymentMethodsSorting() {
  const paymentMethods = document.getElementById("payments-list");
  const paymentMethodIds = Array.from(paymentMethods.children).map(
    paymentMethod => paymentMethod.dataset.paymentid
  );

  const formData = new FormData();
  paymentMethodIds.forEach(id => formData.append("paymentMethodIds[]", id));
  formData.append("action", "sort");

  settingsPostForm("endpoints/payments/sort.php", formData, {
    fallbackErrorMessage: translate("failed_sort_payment_methods"),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message || translate("failed_sort_payment_methods"));
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("failed_sort_payment_methods")));
    });
}

function toggleLocalizedResetButton(scope) {
  const checkbox = document.getElementById(`reset-${scope}-confirm`);
  const button = document.getElementById(`reset-${scope}-button`);

  if (!checkbox || !button) {
    return;
  }

  button.disabled = !checkbox.checked;
}

function applyLocalizedResetItems(scope, items) {
  items.forEach((item) => {
    if (scope === "categories") {
      const input = document.querySelector(`[data-categoryid="${item.id}"] input[name="category"]`);
      if (input) {
        input.value = item.name;
      }
    }

    if (scope === "currencies") {
      const input = document.querySelector(`[data-currencyid="${item.id}"] input[name="currency"]`);
      if (input) {
        input.value = item.name;
      }
    }

    if (scope === "payment_methods") {
      const paymentName = document.querySelector(`.payments-payment[data-paymentid="${item.id}"] .payment-name`);
      if (paymentName) {
        paymentName.textContent = item.name;
      }
    }
  });
}

function resetLocalizedDefaults(scope) {
  const checkbox = document.getElementById(`reset-${scope}-confirm`);
  const button = document.getElementById(`reset-${scope}-button`);

  if (!checkbox || !button || !checkbox.checked) {
    return;
  }

  button.disabled = true;

  settingsPostJson("endpoints/settings/reset_localized_defaults.php", { scope }, {
    fallbackErrorMessage: translate("unknown_error"),
  })
    .then((data) => {
      if (data.success) {
        applyLocalizedResetItems(scope, data.items || []);
        showSuccessMessage(data.message);
        checkbox.checked = false;
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch((error) => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("unknown_error")));
    })
    .finally(() => {
      toggleLocalizedResetButton(scope);
    });
}


var el = document.getElementById('payments-list');
var sortable = Sortable.create(el, {
  handle: '.drag-icon',
  ghostClass: 'sortable-ghost',
  delay: 500,
  delayOnTouchOnly: true,
  touchStartThreshold: 5,
  onEnd: function (evt) {
    savePaymentMethodsSorting();
  },
});


document.addEventListener('DOMContentLoaded', function () {

  var removePaymentButtons = document.querySelectorAll(".delete-payment-method");
  removePaymentButtons.forEach(function (button) {
    button.addEventListener('click', function (event) {
      event.preventDefault();
      event.stopPropagation();
      let paymentId = event.target.getAttribute('data-paymentid');
      deletePaymentMethod(paymentId);
    });
  });

  if (document.getElementById("ai_type")) {
    initializeAiProfiles();
  }

});

function showCurrencyProvider() {
  const selector = document.querySelector('#fixerProvider');
  const field = document.querySelector('#fixerKey');
  if (!selector || !field) return;
  const keyless = Number(selector.value) >= 2;
  field.disabled = keyless;
  field.closest('.form-group').hidden = keyless;
  field.placeholder = field.dataset.configured === 'true' && field.dataset.provider === selector.value
    ? field.dataset.savedHint : field.getAttribute('aria-label');
}

document.querySelector('#fixerProvider')?.addEventListener('change', () => {
  document.querySelector('#fixerKey').value = '';
  showCurrencyProvider();
});
showCurrencyProvider();

document.querySelector('#removeFixerKey')?.addEventListener('click', async () => {
  if (!confirm(document.documentElement.lang.startsWith('zh') ? '停用自动汇率并删除储存的密钥？' : 'Disable automatic rates and delete the stored key?')) return;
  try {
    await settingsPostForm('endpoints/currency/fixer_api_key.php', { provider: 0, clear: 1 });
    location.reload();
  } catch (error) {
    showErrorMessage(getSettingsRequestErrorMessage(error, translate('unknown_error')));
  }
});

async function addFixerKeyButton() {
  const button = document.getElementById('addFixerKey');
  const input = document.getElementById('fixerKey');
  const provider = document.getElementById('fixerProvider').value;
  button.disabled = true;
  try {
    const data = await settingsPostForm('endpoints/currency/fixer_api_key.php', {
      provider, api_key: input.disabled ? '' : input.value.trim(),
    });
    if (!data.success) throw new Error(data.message);
    input.value = '';
    input.dataset.configured = String(Number(provider) < 2);
    input.dataset.provider = provider;
    showCurrencyProvider();
    document.getElementById('removeFixerKey').hidden = false;
    document.getElementById('convertcurrency').disabled = false;
    const result = data.date ? data : await settingsPostForm('endpoints/currency/update_exchange.php', { force: 'true' });
    if (!result.success) throw new Error(result.message);
    document.getElementById('lastExchangeDate').textContent = result.date;
    const skipped = result.skipped?.length ? ' · ' + (document.documentElement.lang.startsWith('zh') ? '保留旧汇率 ' : 'Unchanged ') + result.skipped.join(', ') : '';
    showSuccessMessage(data.message + skipped);
  } catch (error) {
    showErrorMessage(getSettingsRequestErrorMessage(error, translate('unknown_error')));
  } finally {
    button.disabled = false;
  }
}

function storeSettingsOnDB(endpoint, value) {
  settingsPostJson('endpoints/settings/' + endpoint + '.php', { value: value }, {
    fallbackErrorMessage: translate("unknown_error"),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("unknown_error")));
    });
}

function setShowMonthlyPrice() {
  const showMonthlyPriceCheckbox = document.querySelector("#monthlyprice");
  const value = showMonthlyPriceCheckbox.checked;

  storeSettingsOnDB('monthly_price', value);
}

function setConvertCurrency() {
  const convertCurrencyCheckbox = document.querySelector("#convertcurrency");
  const value = convertCurrencyCheckbox.checked;

  storeSettingsOnDB('convert_currency', value);
}

function setRemoveBackground() {
  const removeBackgroundCheckbox = document.querySelector("#removebackground");
  const value = removeBackgroundCheckbox.checked;

  storeSettingsOnDB('remove_background', value);
}

function setHideDisabled() {
  const hideDisabledCheckbox = document.querySelector("#hidedisabled");
  const value = hideDisabledCheckbox.checked;

  storeSettingsOnDB('hide_disabled', value);
}

function setDisabledToBottom() {
  const disabledToBottomCheckbox = document.querySelector("#disabledtobottom");
  const value = disabledToBottomCheckbox.checked;

  storeSettingsOnDB('disabled_to_bottom', value);
}

function setShowOriginalPrice() {
  const showOriginalPriceCheckbox = document.querySelector("#showoriginalprice");
  const value = showOriginalPriceCheckbox.checked;

  storeSettingsOnDB('show_original_price', value);
}

function setUpcomingPaymentsLimit() {
  const upcomingPaymentsLimit = document.querySelector("#upcomingpaymentslimit");
  const value = Number(upcomingPaymentsLimit.value);

  storeSettingsOnDB('upcoming_payments_limit', value);
}

function setMobileNavigation() {
  const mobileNavigationCheckbox = document.querySelector("#mobilenavigation");
  const value = mobileNavigationCheckbox.checked;

  storeSettingsOnDB('mobile_navigation', value);
}

function setShowSubscriptionProgress() {
  const showSubscriptionProgressCheckbox = document.querySelector("#showsubscriptionprogress");
  const value = showSubscriptionProgressCheckbox.checked;

  storeSettingsOnDB('subscription_progress', value);
}

function setScreenshotPrivacyMode() {
  const checkbox = document.getElementById("screenshotprivacymode");
  if (!checkbox) {
    return;
  }

  const enabled = checkbox.checked;
  checkbox.disabled = true;

  settingsPostJson('endpoints/settings/screenshot_privacy_mode.php', { value: enabled }, {
    fallbackErrorMessage: translate("unknown_error"),
  })
    .then((data) => {
      if (!data.success) {
        checkbox.checked = !enabled;
        showErrorMessage(data.message);
        return;
      }

      window.WallosScreenshotPrivacy?.setEnabled?.(enabled);
      showSuccessMessage(data.message);
      window.setTimeout(() => window.location.reload(), 320);
    })
    .catch((error) => {
      checkbox.checked = !enabled;
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("unknown_error")));
    })
    .finally(() => {
      checkbox.disabled = false;
    });
}

function setWeekStartsSunday() {
  const weekStartsSundayCheckbox = document.querySelector("#weekstartssunday");
  if (!weekStartsSundayCheckbox) {
    return;
  }

  storeSettingsOnDB('week_starts_sunday', weekStartsSundayCheckbox.checked);
}

function saveCategorySorting() {
  const categories = document.getElementById("categories");
  const categoryIds = Array.from(categories.children).map(c => c.dataset.categoryid);

  const formData = new FormData();
  categoryIds.forEach(categoryId => formData.append("categoryIds[]", categoryId));
  formData.append("action", "sort");

  settingsPostForm("endpoints/categories/category.php", formData, {
    fallbackErrorMessage: translate("unknown_error"),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(getSettingsRequestErrorMessage(error, translate("unknown_error")));
    });
}


var el = document.getElementById('categories');
var sortable = Sortable.create(el, {
  handle: '.drag-icon',
  ghostClass: 'sortable-ghost',
  delay: 500,
  delayOnTouchOnly: true,
  touchStartThreshold: 5,
  onEnd: function (evt) {
    saveCategorySorting();
  },
});

let aiProfiles = [];
let aiProfileFetch = 0;
const selectedAiProfileId = () => Number(document.getElementById("ai_profile")?.value || 0);

function initializeAiProfiles() {
  const selector = document.getElementById("ai_profile");
  if (!selector) return;
  const profiles = JSON.parse(document.getElementById("ai-profiles-data").textContent);
  renderAiProfiles(profiles, profiles[0]?.id || 0);
  selector.addEventListener("change", applyAiProfile);
  document.getElementById("activateAiProfile").addEventListener("click", () => changeAiProfile("activate"));
  document.getElementById("deleteAiProfile").addEventListener("click", event => {
    if (window.confirm(event.currentTarget.dataset.confirm)) changeAiProfile("delete");
  });
  document.getElementById("ai_ollama_host").addEventListener("input", updateAiKeyHint);
}

function renderAiProfiles(profiles, id) {
  aiProfiles = profiles;
  const selector = document.getElementById("ai_profile");
  selector.replaceChildren(...profiles.map(profile => new Option(
    (profile.is_active ? selector.dataset.active + ' · ' : '') + profile.label, profile.id
  )), new Option('＋ ' + selector.dataset.new, 0));
  selector.value = String(id);
  applyAiProfile();
}

function applyAiProfile() {
  aiProfileFetch++;
  const profile = aiProfiles.find(p => p.id === selectedAiProfileId());
  document.getElementById("ai_profile_name").value = profile?.profile_name || "";
  document.getElementById("ai_enabled").checked = Boolean(profile?.enabled);
  document.getElementById("ai_type").value = profile?.type || "chatgpt";
  document.getElementById("ai_api_key").value = "";
  document.getElementById("ai_ollama_host").value = profile?.url || "";
  document.getElementById("ai_model").value = profile?.model || "";
  document.getElementById("ai_models").replaceChildren();
  document.getElementById("ai_run_schedule").value = profile?.run_schedule || "manual";
  document.getElementById("activateAiProfile").hidden = !profile || Boolean(profile.is_active);
  document.getElementById("deleteAiProfile").hidden = !profile;
  document.getElementById("runAiRecommendations").classList.toggle("hidden", !profile?.is_active || !profile?.enabled);
  toggleAiInputs();
}

function updateAiKeyHint() {
  const profile = aiProfiles.find(p => p.id === selectedAiProfileId());
  const type = document.getElementById("ai_type").value;
  const field = document.getElementById("ai_api_key");
  const host = document.getElementById("ai_ollama_host").value.trim();
  const saved = profile?.has_key && profile.type === type && (type !== "openai-compatible" || host === profile.url);
  field.placeholder = saved ? field.dataset.saved : field.dataset.default;
}

async function changeAiProfile(action, fields = {}) {
  const controls = document.querySelectorAll('#settings-ai input, #settings-ai select, #settings-ai button');
  const disabled = Array.from(controls, element => element.disabled);
  const profile_id = selectedAiProfileId();
  controls.forEach(element => { element.disabled = true; });
  try {
    const data = await settingsPostJson('endpoints/ai/save_settings.php', {action, profile_id, ...fields});
    if (!data.success) return showErrorMessage(data.message);
    renderAiProfiles(data.profiles, data.selected_id);
    showSuccessMessage(data.message);
  } catch (error) {
    showErrorMessage(getSettingsRequestErrorMessage(error, translate('unknown_error')));
  } finally {
    controls.forEach((element, index) => { element.disabled = disabled[index]; });
  }
}

function fetch_ai_models() {
  const request = ++aiProfileFetch;
  const endpoint = 'endpoints/ai/fetch_models.php';
  const type = document.querySelector("#ai_type").value;
  const api_key = document.querySelector("#ai_api_key").value.trim();
  const ollama_host = document.querySelector("#ai_ollama_host").value.trim();
  const modelSelect = document.querySelector("#ai_models");

  settingsPostJson(endpoint, { type, api_key, ollama_host, profile_id: selectedAiProfileId() }, {
    fallbackErrorMessage: translate('unknown_error'),
  })
    .then(data => {
      if (request !== aiProfileFetch) return;
      if (data.success) {
        modelSelect.innerHTML = '';
        data.models.forEach(model => {
          const option = document.createElement('option');
          option.value = model.id;
          option.textContent = model.name;
          modelSelect.appendChild(option);
        });
        document.getElementById('ai_model').focus();
        showSuccessMessage(translate('success'));
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      if (request === aiProfileFetch) showErrorMessage(getSettingsRequestErrorMessage(error, translate('unknown_error')));
    });
}

function toggleAiInputs(reset = false) {
  if (reset) {
    aiProfileFetch++;
    document.getElementById("ai_api_key").value = "";
    document.getElementById("ai_models").replaceChildren();
    document.getElementById("ai_model").value = "";
  }
  updateAiKeyHint();
  const type = document.getElementById("ai_type").value;
  const apiKeyInput = document.getElementById("ai_api_key");
  const apiKeyToggleButton = document.getElementById("toggleAiApiKey");
  const apiKeyToggleIcon = apiKeyToggleButton?.querySelector("i");
  const urlGroup = document.getElementById("ai_url_group");
  const urlInput = document.getElementById("ai_ollama_host");
  const testButtonUrl = document.getElementById("fetchModelsButton2");
  const testButtonKey = document.getElementById("fetchModelsButton");

  // Reset key visibility
  apiKeyInput.type = "password";
  apiKeyToggleIcon?.classList.replace("fa-eye-slash", "fa-eye");

  if (type === "ollama") {
    apiKeyInput.classList.add("hidden");
    apiKeyToggleButton?.classList.add("hidden");
    testButtonKey.classList.add("hidden");      // hide key-row Test
    urlGroup.style.display = "";
    urlInput.placeholder = "http://localhost:11434";
    testButtonUrl.classList.remove("hidden");   // show url-row Test
  } else if (type === "openai-compatible") {
    apiKeyInput.classList.remove("hidden");
    apiKeyToggleButton?.classList.remove("hidden");
    testButtonKey.classList.remove("hidden");   // show key-row Test
    urlGroup.style.display = "";
    urlInput.placeholder = "http://localhost:11434/v1";
    testButtonUrl.classList.add("hidden");      // hide url-row Test
  } else {
    apiKeyInput.classList.remove("hidden");
    apiKeyToggleButton?.classList.remove("hidden");
    testButtonKey.classList.remove("hidden");   // show key-row Test
    urlGroup.style.display = "none";
    testButtonUrl.classList.add("hidden");      // hidden anyway (group hidden)
  }
}

function toggleAiApiKeyVisibility() {
  const apiKeyInput = document.getElementById("ai_api_key");
  const apiKeyToggleButton = document.getElementById("toggleAiApiKey");
  if (!apiKeyInput || !apiKeyToggleButton) {
    return;
  }

  const icon = apiKeyToggleButton.querySelector("i");
  const isPassword = apiKeyInput.type === "password";
  apiKeyInput.type = isPassword ? "text" : "password";

  if (icon) {
    icon.classList.toggle("fa-eye", !isPassword);
    icon.classList.toggle("fa-eye-slash", isPassword);
  }
}

function saveAiSettingsButton() {
  const aiEnabled = document.querySelector("#ai_enabled").checked;
  const aiType = document.querySelector("#ai_type").value;
  const aiApiKey = document.querySelector("#ai_api_key").value.trim();
  const aiOllamaHost = document.querySelector("#ai_ollama_host").value.trim();
  const aiModel = document.querySelector("#ai_model").value;
  const aiRunSchedule = document.querySelector("#ai_run_schedule").value;

  return changeAiProfile("save", {
    profile_name: document.getElementById("ai_profile_name").value.trim(),
    ai_enabled: aiEnabled,
    ai_type: aiType,
    api_key: aiApiKey,
    ollama_host: aiOllamaHost,
    model: aiModel,
    ai_run_schedule: aiRunSchedule,
  });
}

function runAiRecommendations() {
  const endpoint = 'endpoints/ai/generate_recommendations.php';
  const button = document.querySelector("#runAiRecommendations");
  const spinner = document.querySelector("#aiSpinner");

  button.classList.add("hidden");
  spinner.classList.remove("hidden");

  settingsPostJson(endpoint, {}, {
    fallbackErrorMessage: translate('unknown_error'),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      showErrorMessage(getSettingsRequestErrorMessage(error, translate('unknown_error')));
    })
    .finally(() => {
      button.classList.remove("hidden");
      spinner.classList.add("hidden");
    });

}
