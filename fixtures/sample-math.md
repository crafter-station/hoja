# Attention Notes

Scaled dot-product attention maps a query $Q \in \mathbb{R}^{n \times d_k}$ and key-value pairs $(K, V)$ to an output:

$$\operatorname{Attention}(Q, K, V) = \operatorname{softmax}\!\left(\frac{Q K^T}{\sqrt{d_k}}\right) V$$

## Multi-Head Attention

$$\operatorname{MultiHead}(Q, K, V) = \operatorname{Concat}(\text{head}_1, \dots, \text{head}_h) W^O$$

where $\text{head}_i = \operatorname{Attention}(Q W_i^Q, K W_i^K, V W_i^V)$.

| Hyperparameter | Base | Big |
| --- | --- | --- |
| $d_{\text{model}}$ | 512 | 1024 |
| $h$ (heads) | 8 | 16 |
| $d_k = d_v$ | 64 | 64 |
